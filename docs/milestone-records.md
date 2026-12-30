# Milestone records

Text from the roadmap at commit 1f701016 (M8 to M22), 16768761 (M23),
e9b6b107 (M24), e87e0e12 (M25), 4ca064b1 (M26), 6f155a35 (M27) and
3e6b76ec (M28) that tests, ADRs and docs cite: the works lists that the owner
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

## M24

M24: Page zoom.

### M24 plan

Works list (confirmed by the owner, 2026-12-24):

1. Keys and wheel: Ctrl+Plus (Ctrl+= and Ctrl+Shift+=, numpad +) zooms
   in one step, Ctrl+Minus (numpad -) zooms out one step, Ctrl+0
   (numpad 0) resets to 100 %. Ctrl + wheel zooms too (owner,
   2026-12-24). The steps are Chromium's: 25, 33, 50, 67, 75, 80, 90,
   100, 110, 125, 150, 175, 200, 250, 300, 400 and 500 % (step 1 checks
   them). Steps per wheel notch, held keys, and who gets the key or wheel
   event first, the page or the browser, follow Chromium (step 1
   measures them; for example a map that zooms itself on Ctrl + wheel
   and cancels the event).
2. The whole page zooms as in Chromium: text, boxes, borders, images,
   SVG, canvases, WebGL, video, frames. The page's width in CSS px
   changes with the zoom, so the page lays out again (media queries,
   viewport units, line breaks). The page sees the zoom as in Chromium:
   `devicePixelRatio`, `innerWidth` and `innerHeight`, the `resize`
   event, `matchMedia` changes; images from `srcset` load again for the
   new pixel density.
3. The toolbar and the status bubble do not zoom. When the zoom is not
   100 %, a button at the right end of the address field shows it
   ("110%"); a click resets the zoom to 100 % (as Firefox; owner,
   2026-12-24).
4. The zoom belongs to the site, as in Chromium (the host; step 1
   measures the rule). A navigation to another host shows that host's
   zoom (100 % at first). Back on the first host, its zoom returns, also
   through Back, Forward and Reload. swb keeps the zooms while it runs,
   not on disk: a restart starts at 100 % (owner, 2026-12-24).
5. After a zoom step, the part of the page at the top of the window
   stays there as in Chromium (step 1 measures Chromium's rule).
   Clicks, hover, scrolling, text selection, the caret, fullscreen and
   pointer lock work at every zoom level.
6. The pages render as in Chromium at the zoom levels: the fixtures at
   50, 67, 80, 90, 110, 125, 150 and 200 %, compared with Chromium at the
   same zoom; step 1 sets the scores. At 100 % nothing changes (`just
   snapshot` equal).
7. A zoom step on the large targets (Wikipedia, YouTube, GitHub) shows
   its first frame within a time that step 1 sets, with Chromium's time
   as the reference.
8. Robustness: zoom steps on the hostile pages at 25 % and 500 %, fast
   key repeats, a zoom while the page loads, in fullscreen, with pointer
   lock, with a WebGL canvas and with a video: no crash, no hang. The
   hostile set and the checks pass (`just check`, `just check-media`,
   `just check-webgl`).
9. The owner's try in the GUI.

Not in M24: zoom of the text only (a Firefox option); pinch zoom
(touchpad gestures, the visual viewport); a default zoom setting and a
zoom menu; zooms saved on disk; zoom in headless runs (`--scale` and
`page.setViewport` stay as they are, and the tests use them).

Steps:

1. Survey (no change to swb; results below). 1a (`implementer`, tools
   only): window cases of the probe tool (Chromium with a window on a
   private Xvfb, keys and wheel through XTEST, so that the browser's own
   zoom sees them) and `compare --scale`. 1b (`measurer`): Chromium's zoom
   behaviour, three runs; swb against Chromium at the zoom scales. 1c
   (`implementer`): the references with a real device scale factor (1b
   showed that DevTools' scale emulation differs from a zoom), the
   width-only baseline, the causes of the gaps. The timing run of works
   item 7 waits for the owner's agreement.
2. ADR 0063, page zoom (done): the page scale is the desktop's scale times
   the zoom; the steps and the input rules of step 1; the zoom per host
   (in the GUI; step 3 moved it to the page); what the page sees; layout at the device scale (each of swb's
   roundings that copy Chromium at scale 1 is made in device px); the
   toolbar at the desktop's scale; the limits.
3. The engine (`implementer`, done; results below): the zoom in the engine API (the page
   scale is the desktop's scale times the zoom; `devicePixelRatio`,
   `innerWidth` and the fractional layout width, `outerWidth` and
   `screen.width` without the zoom), the events of a step in Chromium's
   order, the scroll rule (with a new window case: a page whose text wraps
   differently after a step, for scroll anchoring), the key and wheel rules
   of step 1 where the engine decides them (a cancelled `keydown` or
   non-passive `wheel` keeps the zoom), an automation method for the tests,
   and the probe's window cases in swb through it.
4. Layout at the device scale (`implementer-hard`; step 1 found the
   causes; 4a to 4f done, results below): at a scale other than 1, Chromium lays a page out in device
   pixels and swb in CSS px. 4a: the heights of text lines in whole device
   px, border widths rounded down to whole device px, text shaped at the
   device size (font size times the scale), with the same results as
   today at scale 1 (`just snapshot` equal); this applies to a desktop
   scale other than 1 too, where Chromium does the same. 4b: the `srcset`
   choice when the needed width equals a candidate's width (Chromium takes
   the larger one). 4c: a diagnosis of Wikipedia at the widths of the zoom
   levels (its geometry drops by 0.59 at 1024 and at 1422 to 2560 CSS px at
   scale 1); fix what is small, the rest to the backlog with the owner's
   agreement. The split and the agent of each part can change after the
   ADR. Step 3 adds to 4a: the departures of `crates/automation/tests/
   zoom.rs` that are layout (`bw` and `ResizeObserver` widths in 1/64 px,
   the line layout of the scroll cases at 80, 90 and 110 %) become equal,
   and the scroll offsets of scroll containers of elements, which keep
   whole CSS px, follow Chromium under a zoom (measure first; the
   document's are whole device px since step 3).
5. The GUI (`implementer`; done, results below): the keys and the wheel (the page first),
   the steps, the zoom per host, the page at the zoomed scale under the
   toolbar and the status bubble at the desktop's scale (the composer
   with two scales; this takes in the backlog item on thin toolbar lines
   at scales below 1, "GUI and input"), the percent button, the input
   coordinates, the numpad keys as `Key::Keypad` (winit's
   `KeyLocation::Numpad` and the Num Lock state) through
   `Page::browser_key_down`, Ctrl + wheel through `Page::zoom_wheel`, the
   scroll indicator under a zoom (`swb_paint::scroll_indicator` uses the
   range without the zoom's device-px rounding: less than 1 CSS px); the
   CSS viewport at a desktop scale D as the window times `1 / D` in `f32`
   (`crates/swb/src/gui/mod.rs` divides by D today: at D = 1.5 that gives
   853.33331 for 1280 px, where Chromium's rule of step 4b needs
   853.33337); `swbtools gui-zoom` on Xvfb (keys, wheel, button, the
   per-host rule, the scroll rule) with `gui_checks.py`.
6. Exit (done, results below): the hostile cases of item 8, the
   comparisons of item 6, the exit test
   `crates/automation/tests/m24_exit.rs`, the owner's try
   (done 2026-12-26: "all looks fine"; rule B not built). 6a
   (`implementer`): the tools: `swbtools hostile --zoom Z` (the set at
   a 1280 x 800 window zoomed to Z), `swbtools gui-zoom --robust` (fast
   presses, the extremes, a zoom while loading, fullscreen, pointer lock,
   a WebGL canvas, a video), the `gui-latency` trace `zoom-steps` for
   item 7. 6b (`measurer`): the hostile set at 25 % and 500 % in the
   three builds, the comparison tables of item 6 at the final code,
   `just snapshot` at 100 % against the end of M23. 6c: the timing run of
   item 7 (with the owner's agreement). 6d (`implementer`): the exit test.

### M24 step 1: results (2026-12-24)

Tools: `docs/testing.md`, "Probe page zoom (M24 step 1a)" and "At a scale:
`compare --scale Z [--width-only]`". Data: `out/m24/s1b/report.md` and
`out/m24/s1c/report.md` (local).

Chromium's zoom (`tools/probes/zoom-chromium.json`, 63 window cases, three
equal runs; desktop scale 1, a 1280 x 800 page area):

- Steps: 25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250,
  300, 400 and 500 %; 33 and 67 % are 1/3 and 2/3. `devicePixelRatio` is
  the desktop's scale times the zoom (at a desktop scale of 2: 2.2, 2.0,
  1.8 for 110, 100 and 90 %).
- Keys, on `keydown` with Ctrl: `=` (Ctrl+= and Ctrl+Shift+=) and numpad
  + zoom in; `-` and numpad - zoom out; `0` and numpad 0 with Num Lock on
  reset. Numpad 0 with Num Lock off (`Insert`) does nothing. The page gets
  `keydown` (Control, then the key) and `keyup`, no `keypress`. A page that
  cancels the `keydown` keeps its zoom; a cancelled `keypress` or `keyup`
  does not stop it. A held key zooms one step: its repeats do not zoom.
- Ctrl + wheel: one step per notch (three notches, three steps). The page
  gets `wheel` with `ctrlKey`, `deltaMode` 0 and `deltaY` 120 divided by
  the zoom, and does not scroll. A non-passive `wheel` listener that
  cancels keeps the zoom; a passive one (also a window listener with the
  default options) does not.
- What the page sees: `innerWidth` and `innerHeight` are the CSS size
  rounded (1164 x 727 at 110 %), the layout width is fractional (1163.64);
  `outerWidth`, `screen.width` and `visualViewport.scale` (1) do not
  change. Per step: `resize`, `visualViewport` `resize`, `scroll`, the
  `matchMedia` changes, then `ResizeObserver`.
- Scroll: `scrollY` (CSS px) stays, limited to the new maximum; going back
  to 100 % does not restore a limited position. Measured on a page of
  lines of fixed height only (no text that wraps differently).
- Per site: the zoom belongs to the host name; the port does not count
  (two ports of 127.0.0.1 share it), `localhost` is another host. A
  navigation inside the host, Reload, Back and Forward keep it;
  `about:blank` is at 100 %; a `file:` page with another query string is at
  100 %. Every frame, also one of another host, has the top page's zoom.

Rendering (1b and 1c; swb's release build of 16768761 with `media` and
`webgl`):

- A real device scale factor (`--force-device-scale-factor`) gives the
  same layout and pixels as a zoom (the 15 `z9-*` pages at 67 to 150 %:
  boxes 0.00 px apart). DevTools' scale emulation does not: there a border
  keeps its CSS width. The tools use the real scale.
- At a scale other than 1, Chromium lays the page out in device pixels:
  (1) the height of a text line is whole device px (14 px text: 15.56 CSS
  px at 90 %, 15 in swb); (2) border widths are rounded down to whole device
  px (1 px is 1.11 CSS px at 90 %, 0.67 at 150 %; 3 px is 2.22 at 90 %); (3)
  text is shaped at the device size, so text widths change by up to 0.2 %.
  swb lays out in CSS px and applies the scale only to the raster, so its
  boxes do not change with the scale. The differences add up down a page:
  34.5 px at the end of Hacker News at 90 %.
- The scale effect (the scores at scale Z minus the scores of both
  browsers at scale 1 with the same CSS width), means over the 14 page
  fixtures: geometry -0.04 (at 2) to -0.22, pixels -0.010 to -0.021; over
  15 JavaScript fixtures at 0.67, 0.9, 1.25 and 2: geometry -0.03 to -0.18,
  pixels -0.015 to -0.045. Worst: Hacker News (geometry -0.91 at 80 and
  90 %, pixels -0.09 at 150 %), Wikipedia (geometry -0.80 at 110 %),
  GitHub (-0.51 at 50 %), Craigslist posting (-0.46 at 110 %), senko.net
  (-0.38). None for the clock, the racing game and the YouTube page.
- `srcset` at 150 % (853.33 CSS px): where the needed width equals a
  candidate's width (`25vw`, `50vw`), Chromium takes the next larger
  candidate and swb the smaller one (22 of 138 images of the BBC page).
- Effects of the width, not of the zoom (both browsers at scale 1 with the
  zoomed CSS width): the BBC page at every width (the fixture lacks the
  `srcset` candidates of other widths, and the two browsers lay out a
  failed image with `alt` differently; backlog); Wikipedia at 1024 and at
  1422 to 2560 CSS px (geometry -0.59; step 4c); GitHub and Craigslist at
  640 CSS px (backlog).

The numbers of the works items:

- Items 1, 2, 4 and 5: the rules above; swb follows them.
- Item 6: for every page fixture and JavaScript fixture at every zoom
  scale of the comparison, the scale effect is at least -0.05 in geometry
  and -0.02 in pixels; the mean over the fixtures at each scale is at
  least -0.01 in both. At 100 % the scores do not change. Step 4 reports
  the remaining effect; a target that the device-pixel rules cannot reach
  goes to the owner.
- Item 7: in the GUI, the time from a zoom key to the first frame at the
  new zoom is at most 100 ms on each of the Wikipedia, YouTube and GitHub
  fixtures (step 6 measures it on Xvfb; a timing run). The timing run of
  2026-12-24 (owner's agreement; `out/m24/timing/report.md`, load 1 to 3):
  Chromium, from the `eval` before `ctrl+equal` to the second
  `requestAnimationFrame` after `resize` (the first frame at the new zoom
  is between the first and the second), median of three runs: Wikipedia
  27 ms, YouTube 68 ms, GitHub 38 ms. swb (release, step 4a; headless, the
  zoom key and a screenshot, median of 10): 43, 28 and 98 ms, of which a
  screenshot without a change (raster and PNG) takes 31, 8 and 23 ms; the
  style, layout and display list of a step take 13, 3 and 59 ms. GitHub
  runs the full style twice per step (backlog, "Style and restyle").

### M24 step 3: results (2026-12-24)

The zoom is in the engine (`crates/engine/src/page/zoom.rs`, ADR 0063
sections 1 to 4, amended) and in the automation API (`page.zoom`,
`page.setZoom`, `input.browserKey`, `input.zoomWheel`, `zoom` in
`page.info`; `docs/automation.md`). The probe tool runs the window cases
in swb (`--with-swb`). Data: `out/m24/notes-3.md` (local).

- `crates/automation/tests/zoom.rs`: 48 window cases of
  `tools/probes/zoom-chromium.json` run in swb with their steps; every
  answer equals Chromium's apart from the departures that its module
  comment lists, each compared by a rule (`docs/testing.md`, "Probe page
  zoom"). Works items 1 (keys and wheel), 4 (per host) and 5 (scroll) hold
  in the engine; the GUI follows in step 5.
- At 100 %: `just snapshot` before and after equal (418 files); `just
  check` green.
- The map of hosts is in the page, not in the GUI: a new document gets
  its zoom before its first layout, and only the page sees every
  navigation (ADR 0063 section 3, amended).
- Scroll anchoring: Chromium keeps none across a zoom step. On 150
  paragraphs that wrap differently at each zoom (`scroll-wrapped`, three
  equal runs), `scrollY` stays 3000 and the first visible paragraph
  changes (P75 at 100 %, P62 at 125 %, P84 at 75 %). swb keeps `scrollY`
  too and adds no anchoring.
- Under a zoom, Chromium's scroll offsets are whole device px: after a
  step `scrollY` is `round(scrollY * Z) / Z` (5013 becomes 5012.727 at
  110 %), and the end of the page is rounded down to a device px. swb
  does the same for the document; scroll containers of elements keep
  whole CSS px (step 4).
- `innerHeight` (and the root's `clientHeight`) is the height rounded to
  1/64 px and then down (8 of 8 values under a zoom, and 1200 for 1199.9994
  under a device scale of 0.666667; swb rounded to the nearest). For `innerWidth` no rule of the value
  fits (1164 for 1163.64, 426 for 426.67); swb rounds to the nearest, and
  the test allows 1 px (backlog).
- A zoom step fires `scroll` at a scrolled document also when `scrollY`
  does not change, and `resize` in frames also when their CSS size does
  not change. Chromium's `wheel` event shows the zoom from before or from
  after its notch (it varies between runs); swb uses the zoom from before.
- Fixed: `(resolution: Ndpi)` was false at 90 % (an `f32` rounding in the
  parse; a value in dpi or dpcm now equals the ratio within 2 ulp).
- Review: Ctrl + wheel with a huge delta hung the page (an `f32` loop that
  never ended); a call now makes at most the steps to the end of the list.

### M24 step 4a: results (2026-12-24)

Layout at the device scale (ADR 0063 section 5, "As built"): under a
page scale S other than 1, swb makes Chromium's roundings in device px:
border and outline widths, text shaped at the device size, line metrics,
the half-leading, `sub` and `super`, small capitals, form control widths,
`width` and `height` px lengths, flex line breaking, the layout units of
scripts, `ResizeObserver` sizes, the viewport's `scrollHeight`, and the
scroll offsets and ranges of the document and of elements. Every rule
comes from Chromium with a real device scale (the 86 `z4-*` cases of
`tools/probes/zoom-scale.json` at six or eight scales, and the window
cases `scroller-*`; three equal runs each); swb gives Chromium's values apart
from 6 of 2,272 numbers in `z4-lines` and 2 of 288 in `z4-leading`. The
cases at 1.5 and 2 are real device scales, so the rules hold on a HiDPI
desktop too. Data: `out/m24/notes-4a.md`, `out/m24/s4a/tables.md`
(local).

- Works item 6, the scale effect (geometry / pixels), means over the 14
  page fixtures at 0.5, 0.667, 0.8, 0.9, 1.1, 1.25, 1.5 and 2: before
  -0.04 to -0.22 / -0.011 to -0.021, after -0.001, 0.000, -0.008,
  -0.002, -0.054, 0.000, -0.021, -0.016 / -0.001 to -0.004. Over the 15
  JavaScript fixtures at 0.667, 0.9, 1.25 and 2: before -0.03 to -0.18 /
  -0.015 to -0.058, after -0.008, -0.007, -0.006, -0.001 / -0.010,
  +0.010, -0.006, +0.001. Hacker News at 90 %: geometry -0.91 to 0.00.
- Misses: `wikipedia-web-browser` (page) at 0.5, 0.8, 0.9, 1.1, 1.5 and 2
  (the width itself, step 4c, and lengths not in layout units); it alone
  takes the page means at 1.1, 1.5 and 2 past -0.01 (without it -0.001,
  0.000 and -0.001). `bbc` pixels at 1.5 and 2 (step 4b and failed
  images); `git-kernel-org` (JavaScript; low at scale 1 already);
  `github-swb` at 0.667 and `ars-technica` at 0.5 (pixels; not
  diagnosed); `osm-zagreb` (JavaScript; not deterministic). Backlog lines
  "(M24 step 4a)".
- `crates/automation/tests/zoom.rs`: `bw`, the `ResizeObserver` widths and
  the scroll heights, maxima and offsets of the scroll cases are equal to
  Chromium's; one rule stays (the first visible line far down a page
  within 0.25 px; `scroll-wrapped` within 4 px: margins are not in layout
  units). New unit tests: `crates/layout/src/scale_tests.rs`, `fonts`,
  `compute.rs`, `cssom/resolved`.
- At 100 %: `just snapshot` equal (418 files) apart from the 12 `@2`
  shots, which move towards Chromium (`compare --scale 2` equal or better
  for 11; `wikipedia-web-browser` geometry 0.801 to 0.782 while its pixels
  go from 0.986 to 1.000: the lengths not in layout units). `just check`
  green; hostile set 815 ok, 1 known failure.
- Review: no bugs. Fix round: (1) the scroll rule uses S, not Z: the 6
  `z4-scroll-*` cases (0.667 to 2) show offsets and ranges of elements
  and of the document in whole device px at S (`round(v * S) / S`; at
  S = 2, 1235.3 becomes 1235.5). At desktop scale 2 and zoom 1, swb's
  offsets are now multiples of 0.5 CSS px; at desktop scale 1 nothing
  changes. (2) `crates/automation/tests/zoom_scale.rs` checks all 86
  `z4-*` cases against Chromium's answers (10 departure rows, 11.5 s).
  It found two differences, now in the backlog: the computed
  `outline-width: medium` and `input size=20` at 1.1. (3) Tiny fonts
  above S = 1 keep a non-negative ascent; a scale that is not finite or
  not above 0 counts as 1 in style. (4) The release-only stack overflow
  of `deep_nesting` exists before the step too (backlog, M5). Snapshot
  equal before and after the fix round (418 files). Data:
  `out/m24/notes-4a-fix.md` (local).

### M24 step 4b: results (2026-12-25)

The `srcset` choice where a candidate is exactly as wide as the image
needs (ADR 0063 section 4). 104 new Chromium cases (`srcsetb-*` of
`tools/probes/zoom-images.json`, three equal runs):

- A `px` source size takes the exact candidate (`213.333px` at 1.5 takes
  `320w`, `213.334px` takes `480w`). `x` descriptors: the exact one.
- `vw` at an exact boundary: Chromium takes the next larger candidate at
  1.5 and 0.75, the exact one at 14 other scales; `10vw` at 1.5 the exact
  one.
- The step 1 guess (the viewport in layout units of 1/64 px) does not
  fit. The rule that fits all 138 cases with `w` descriptors is `f32`
  arithmetic in a given order: viewport = window x (1 / Z), `vw` =
  viewport x (percent / 100), density = `w / size`, taken if at least the
  scale. Of about 100 variants tried, two fit (`V * (p / 100)` and
  `V / 100 * p` agree on every case). swb's old viewport `window / Z`
  fails 14 to 26 cases, its old `vw` order one.
- Changes: `zoomed_view` (the viewport as a product), `vw` in media
  queries and `sizes` (`swb_css`), a 138-row Rust test of Chromium's
  answers, and the probe tool, which now gives swb the same `f32`
  viewport at `--scale` (its old 853.3333 was one `f32` step below the
  zoom's 853.333374 and hid the difference).
- The BBC page at 150 %: `compare --js bbc --scale 1.5` pixels 0.9547 to
  0.9886; `compare bbc --scale 1.5` (fixture) 0.9347 to 0.8764, from
  candidates that the fixture lacks (backlog). Snapshot at 100 % equal
  (418 files); `just check` green. Data: `out/m24/notes-4b.md` (local).

### M24 step 4c: results (2026-12-25)

Wikipedia at the CSS widths of 50, 67, 80, 90 and 125 % (2560, 1920,
1600, 1422 and 1024 px), both browsers at scale 1 (`compare --scale Z
--width-only`): geometry 0.41 against 0.998 at 1280, 1164, 853 and 640.
Diagnosis only, no code change; new probe file
`tools/probes/wikipedia-widths.json`.

- Cause 1, 99.4 % of the differing boxes: multi-column layout. The
  references have `column-width: 30em` (432 px); Chromium sets them in 2
  columns from a container of 878.4 px, swb in 1. At 1024 px and at
  1422 px and more the container is 976 or 948 px, so the list is 264 px
  higher in swb and every box below it moves (2,136 of 4,052 boxes at
  1600 px). Below 1280 px the table of contents takes a column and the
  container is narrower than 878.4 px. Backlog (owner, 2026-12-25).
- Cause 2, 5 boxes: a line fit 1/64 px apart when a line starts inside a
  text item. Backlog (owner, 2026-12-25).
- Not explained here: Wikipedia's scale effect at 80, 90, 110, 150 and
  200 % after step 4a (geometry -0.16, -0.07, -0.75, -0.29, -0.22), which
  compares the real scale with the same width. Step 4a names lengths that
  are not in layout units; a 1/64 px line fit as in cause 2 would act the
  same way. It is a miss of works item 6 until shown otherwise.

### M24 steps 4d to 4f: results (2026-12-25)

4d, diagnosis of Wikipedia's scale effect (data: `out/m24/notes-4d.md`,
local): two causes, both lengths that swb does not round as Chromium
does (Chromium 148, new probe cases `lh-x*` and `mp-x*` in
`tools/probes/wikipedia-widths.json`); the line fit of step 4c is not
one of them.

- A, line heights: Chromium makes them whole 1/64 device px (a length
  R(L * S), a number F(n * R(font-size * S)); 66 of 66 cases at six
  scales). On Wikipedia each line drifts by 0.02 CSS px at 110 %.
- B, margins and paddings: F(L * S). On Wikipedia it moves the sidebar
  lists: the whole scale effect at 90 %.

4e, rule A at S other than 1 (ADR 0063 section 5): one function
(`ComputedStyle::used_line_height`) and its caller. At S = 1 nothing
changes (snapshot equal); 3 of the 12 `@2` shots change: Wikipedia
geometry 0.78 to 0.998, ars-technica pixels equal, senko-rts pixels
0.9833 to 0.9746 (cause not confirmed; backlog).

- Works item 6, mean scale effect of the 14 page fixtures (geometry /
  pixels), before and after: 0.8 -0.008/-0.0014 to +0.000/-0.0003, 1.1
  -0.054/-0.0013 to -0.015/-0.0008, 1.5 -0.021/-0.0004 to
  +0.000/-0.0004, 2 -0.016/-0.0015 to -0.001/-0.0004; the other scales
  unchanged. Wikipedia: 0.8 -0.16 to -0.04, 1.1 -0.75 to -0.22, 1.5
  -0.29 to 0.00, 2 -0.22 to 0.00. JavaScript fixtures: means within
  -0.01 to +0.01 apart from noise (senko-rts at 0.9).
- Pairs still below the target: Wikipedia at 0.5 (-0.057), 0.9 (-0.072)
  and 1.1 (-0.216); `bbc` at 2 (pixels -0.040, missing `srcset`
  candidates); JavaScript `git-kernel-org` at 0.667, 0.9 and 1.25
  (geometry -0.19, -0.16, -0.09) and `osm-zagreb` at 0.667 and 0.9
  (pixels -0.035); JavaScript Wikipedia at 1.25 (pixels -0.054). None
  changed in 4e; only Wikipedia's are diagnosed.
- Wikipedia at 1.1 after 4e: geometry 0.78 against 0.998 width-only
  (790 boxes). Step 4f (diagnosis, data: `out/m24/notes-4f.md`, local):
  the whole rest is rule B. The 4d emulation injected line heights only
  and never covered the main column's margins and paddings, so its share
  of B (5 %) was wrong. The drift is the sum of many steps of 1/64 device
  px (0.014 CSS px at 1.1), one per truncated margin or padding: table
  cell paddings 38 %, list margins 36 %, list items 12 %, headings and
  other `div`s 11 %, paragraphs 5 %. Chromium truncates toward zero,
  negative margins too (probes `mp-neg-x*`). With Chromium's truncated
  values injected as CSS, swb gives the width-only geometry at 0.5,
  0.667, 0.8, 0.9 and 1.1 (8 boxes left, the inline `li` of the backlog)
  and pixels 0.9916 to 0.9943 at 1.1. A fix at compute time, as
  `snap_size` does for `width` and `height`, is about 20 lines in
  `crates/style/src/properties/compute.rs`; `getComputedStyle` then reads
  1.392px at 1.1 for a 1.4px margin, where Chromium reads 1.4px (as for
  `height` today). Percentages, `calc()` and `auto` margins not measured.
- B: not built. The owner tried the zoom in the GUI (2026-12-26) and saw
  no difference from Chromium on Wikipedia at any zoom level and window
  width up to 1920 px. The backlog keeps it ("Layout").
- The scaled Chromium references of step 1c in `out/` (local) gave false
  losses (Hacker News at 0.8: -0.91 against them, 0.00 against a fresh
  capture); all were captured again. Data: `out/m24/notes-4e.md`.

### M24 step 5: results (2026-12-25)

Page zoom in the GUI (ADR 0063 section 6, "As built"): the zoom keys
(main row and numpad, Num Lock on and off) through
`Page::browser_key_down`, Ctrl + wheel through `Page::zoom_wheel`, the
toolbar and the status bubble at the desktop scale and the page at the
page scale, input positions at every zoom, the percent button in the
address field, the zoom per host after navigations, Back, Forward and
reload, the viewport's scroll indicator, toolbar lines of at least 1
device px. All numpad keys now reach pages as keypad keys
(`location` 3, `code` `Numpad*`) and act as the key they stand for. The
page's viewport at a desktop scale D is the window times `1 / D` in
`f32` (step 4b's rule).

- `swbtools gui-zoom` on Xvfb: 54 of 54 checks, three runs.
- At 100 %: `just snapshot` equal (418 files); `just check` green.
- Not tested in a GUI run: desktop scales other than 1 (Xvfb has 1, the
  owner's desktop has 1 too; unit tests only).
- Review: a regression fixed (keypad arrows, Home, End and Page Up/Down
  with Num Lock off did not scroll: the scroll path got the keypad key,
  not the key it acts as) and mixed events for numpad keys typed into a
  field (`keydown` as a digit key, `keyup` as a keypad key). New engine
  tests of the keypad keys (`keypad.rs`, `scrolling.rs`). Small fixes:
  the button's click area follows its drawing, it hides in a narrow
  field, the caret stays visible beside it.
- Wheel: by winit's code, a real mouse gives one zoom step per notch on
  X11 and on Wayland; XTEST gives two events per notch (the tool's
  workaround). On the owner's Wayland desktop one notch gives one step
  (owner, 2026-12-26). Not checked: a Wayland compositor that sends only
  smooth scroll values, which would need several notches per step.

### M24 step 6: results (2026-12-26)

The owner's try (2026-12-26): "all looks fine"; Wikipedia looks right at
every zoom level and window width up to 1920 px, so rule B is not built;
one zoom step per wheel notch on the owner's Wayland desktop; desktop
scale 1. The exit test `crates/automation/tests/m24_exit.rs` gives the
verdict of each works item.

- 6a, tools: `swbtools hostile --zoom Z` (the set in a 1280 x 800 window
  at zoom Z), `swbtools gui-zoom --robust` (7 cases: fast presses, the
  extremes on the GitHub fixture, a zoom while the page loads,
  fullscreen, pointer lock, a WebGL canvas on llvmpipe, a muted video),
  the `gui-latency` trace `zoom-steps` and rows per key in its report.
- 6a found a bug (F1): a zoom key pressed while the document loaded was
  lost when it committed. Chromium (probe cases `load-parts` and
  `load-late-headers`, three runs) gives the zoom to the new host once its
  response head has arrived, else to the page that is shown. swb now
  notes the head of a top-level navigation (`swb_net::HeadSeen`) and
  follows that rule (`crates/automation/tests/zoom_loading.rs`).
- 6b, works item 6 (the run at the final code; `compare --scale` and
  `--width-only`, 14 page fixtures at 8 scales, 15 JavaScript fixtures
  at 4): every scale effect mean is within -0.01 except the page mean at
  1.1 (geometry -0.0154, Wikipedia alone). Pairs below the target:
  Wikipedia at 0.5, 0.9 and 1.1 and JavaScript `git-kernel-org` at
  0.667, 0.9 and 1.25 (geometry -0.06 to -0.22) are rule B: the table
  cells of `git-kernel-org` have paddings of 0.1em (1.333 px); truncated
  to 1/64 device px at 0.667 each row is 17.625 px high, Chromium's
  17.62, against swb's 17.667. `bbc` at 2 and JavaScript Wikipedia at
  1.25 (pixels -0.040 and -0.054) are the fixtures' missing `srcset`
  candidates: Chromium shows the failed image's icon and alt text. The
  JavaScript fixtures vary between runs under load (`osm-zagreb` at 1.25:
  geometry 0.61 and 1.00). At scale 1 the page fixtures equal
  `fixtures/scores.json` within 0.001.
- 6b, works item 8: the hostile set at 100, 25 and 500 % in the default
  (859 cases), media (41) and WebGL (10) builds: no panic, no slow case,
  no error; the known failure `nest-div-100000`. At 500 %
  `backdrop-filter-many-in-long-page` takes 1.12 GiB (limit 1 GiB): the
  page is 30,140 CSS px high in a 256 px wide viewport, so its full-page
  screenshot reaches the cap of 128 Mpx (512 MiB) and its encoding
  doubles that; the same page without filters takes 1.11 GiB, with a
  viewport screenshot 0.1 GiB (headless only; backlog). Five
  `inline-svg-*` cases are inactive at 25 and 500 % (their limit does
  not act at that zoom).
- 6c, works item 7 (timing run, the owner's agreement; GUI on Xvfb,
  `gui-latency --trace zoom-steps --settle 20`, 3 runs each; data
  `out/m24/timing-gui/settle20/report.md`, local): from a zoom key to the
  first frame, Wikipedia 46 ms median (max 51), GitHub 84 ms (max 114;
  Ctrl+0 106 to 108 ms), YouTube 570 ms (max 2.1 s). YouTube's own
  `resize`, `ResizeObserver` and `matchMedia` listeners take 0.4 to 1.6 s
  per step, with 20 to 45 forced layouts of about 10 ms each; the steps
  across 125 and 150 % (853 CSS px) are the slowest. The owner put
  YouTube in the backlog (2026-12-26). With the default settle of 1 s
  YouTube was still starting; the first run's numbers are not used.

## M25

M25: small features from the fork.

### M25 plan

Base: f8b88997. Works list:

1. Network: the `Referer` header with `Referrer-Policy` (documents,
   subresources, `fetch()`, frames, workers; until now swb sends none);
   `Sec-Fetch-Dest`, `Sec-Fetch-Mode`, `Sec-Fetch-Site`,
   `Sec-Fetch-User` and `Upgrade-Insecure-Requests`; a top-level
   document follows its `<meta http-equiv=refresh>` and the `Refresh`
   header (frames already do); the certificate store loads at the first
   request, not at the start.
2. Fetch and Blob: synchronous `XMLHttpRequest` in a window (bounded by
   the task time limit); `blob:` URLs for images, scripts, modules,
   `import()`, style sheets and fonts; the images of revoked Blob URLs
   that nothing shows any more are freed.
3. Script interfaces: all methods of `console`; `CompressionStream` and
   `DecompressionStream`; `navigator.getGamepads()` (swb knows no
   gamepads); Resource Timing (entries of type `resource`, also for
   `fetch()`, and `PerformanceObserver`) and the `stack` of a
   `DOMException`; `ResizeObserver` and `IntersectionObserver` accept
   elements of other documents.
4. JavaScript: a short path in the interpreter for element reads and
   writes of arrays and typed arrays (same results, less time).
5. Style and images: a rule with several classes is filed under its
   rarest class (speed); `getComputedStyle` gives the initial value of
   the properties that swb does not support; images turn as their Exif
   orientation says; `conic-gradient()` and
   `repeating-conic-gradient()` paint; radial and conic gradients work
   as masks. Measured first, then on for all platforms only if Chromium
   148 on Linux does the same: rounded corners clip the content of
   `<img>`; `text-align` moves the static position of an absolutely
   positioned box without offsets.
6. Raster: layers from 192 Ki pixels composite on up to 6 threads; the
   fast paths of images at whole pixels use the threads too; image fills
   in bands (the fork's `IMAGE_BANDS`, macOS only there) are measured
   for speed and pixel differences, and one value holds for all
   platforms.
7. Media: a paused video that becomes visible between the decode of a
   frame and the update that would show it gets its pixels.
8. Exit, as for M25 to M29 above, with hostile cases for Blob URLs,
   compression streams (bombs, endless input), `console` with large and
   cyclic objects, the Resource Timing buffer, synchronous XHR in loops
   and refresh loops.

The license notice: [CONTRIBUTORS.md](../CONTRIBUTORS.md) lists the
contributors, and `LICENSE` names them (owner, 2026-12-26; in the plan's
commit).

Not in M25: the parts of the fork's commits that belong to other
features: script limits of a window and the macOS text weight
(ac85ce0d, 241ce14c), "the user's navigation wins" (5bab7c2f), the
macOS raster scale and the WebGL early flush (6367f900), the IOSurface
window (ec4716dc), SVG images on canvases (a273dbfe, in M26), the
obsolete reflected members and `ARIAMixin` (4e721b24, in M26), aspect
ratios of controls (dc4c69c2, in M28).

Steps (each: `implementer`, then one `reviewer`, then the full checks in
main):

1. Works item 1 (done, results below). ADR 0064 (the referrer and the headers of Fetch
   Metadata), which replaces "swb sends no `Referer`" in ADR 0012, 0028
   and 0031. The probe server logs the `Referer`, `Sec-Fetch-*` and
   `Upgrade-Insecure-Requests` request headers. Fork: 88484747
   (`net/src/referrer.rs`, `engine/src/referrer.rs`), d790de38
   (`net/src/fetch_metadata.rs`), de0f4e5d and 3c61292c
   (`engine/src/page/frame_load.rs`, refresh), 7097d25b (only the
   certificate store in `net/src/network/http.rs`).
2. Works item 2 (done, results below). Fork: a273dbfe (`web/src/xhr.rs`,
   `engine/src/document/api_fetches.rs`, `engine/src/request_queue.rs`;
   not the canvas and WebGL parts), 05596c0e (`engine/src/document/blobs.rs`,
   `net/src/builtin.rs`, `net/src/request.rs` and the loaders), 241ce14c
   (only `engine/src/blob_images.rs` and its hooks).
3. Works items 3 and 4, in two steps: 3a (done, results below; console, compression streams,
   `getGamepads`, the fast path) and 3b (done, results below; Resource Timing, the `DOMException`
   stack, the observers). Fork: de0f4e5d (`js/src/builtins/console.rs`),
   4e721b24 (`web/src/streams/compression.rs`, `deflate.rs`,
   `web/idl/compression.idl`), 241ce14c (`getGamepads`), 6dba543a
   (`web/src/performance/`, `net/src/timing.rs`, the `DOMException`
   stack), ac85ce0d (the observers), 6367f900
   (`js/src/object/element_access.rs`, `ops.rs`, `vm/interp.rs`).
4. Works item 5 (done, results below). Fork: ac85ce0d (`style/src/stylist.rs`; the static
   positions in `layout/src/block.rs`, `inline/lines.rs`,
   `positioned.rs`), dc4c69c2 (`style/src/cssom/resolved/initial.rs`),
   5bab7c2f (`paint/src/image.rs`, `image_animation.rs`), 6dba543a (the
   conic gradients and masks in `paint/src/raster/` and
   `style/src/parse/`), 4e721b24 (the clip of `<img>` in
   `paint/src/display_list/builder.rs`). The fork's
   `tools/probes/css-conic-gradient.json` is measured again.
5. Works items 6 and 7 (done, results below), with `just check-media`. A timing run of the
   raster before and after (`just perf`). Fork: ec4716dc
   (`paint/src/raster/parallel.rs`, `composite.rs`, `raster.rs`),
   db458fdc and 6367f900 (the image fast paths on threads;
   `media/src/pipeline/mod.rs`).
6. Exit (done, results below; the owner's review is open): the scores against the base, the hostile set (also
   `hostile-media`), `crates/automation/tests/m25_exit.rs`, the
   maintenance (CLAUDE.md), then the owner's review.

### M25 step 1: results (2026-12-26)

swb sends `Referer`, `Sec-Fetch-Dest`, `Sec-Fetch-Mode`,
`Sec-Fetch-Site`, `Sec-Fetch-User` and `Upgrade-Insecure-Requests` on
all platforms (ADR 0064). The policy comes from the `Referrer-Policy`
header of documents and style sheets, `<meta name=referrer>`,
`referrerpolicy`, `rel=noreferrer` on `a` and `area`, and the `fetch()`
options. A redirect can reduce the referrer, never extend it, and
`document.referrer` is the `Referer` of the last hop. Web fonts over
http(s) are CORS requests, as in Chromium. A top-level document follows
`<meta http-equiv=refresh>` and the `Refresh` header, at most 64 times
in 10 s of page time. The certificate store loads at the first HTTPS
request.

- `tools/probes/referrer.json`: 239 cases, Chromium 148 values in three
  equal runs; all run in `crates/automation/tests/referrer_probe.rs`.
  The departures are rows there and in the backlog item "`net`/`engine`
  (M25 step 1, ADR 0064)".
- Changed from the fork after the measurements: `<form>` ignores `rel`
  and `referrerpolicy`; the requests of a style sheet use the sheet's
  URL and policy; a worker uses the policy of its script's response;
  `about:blank` documents send no referrer; `location.reload()` uses the
  document as the source; `new Request` with an `init` resets the
  referrer.
- Review: no must-fix finding. Fixed: a refresh within the activation of
  a click sent `Sec-Fetch-User: ?1` (test `page_refresh.rs`);
  `document.referrer` of a document without a request had its own copy
  of the referrer rules without the 4096-byte limit (now
  `Initiator::referrer`).
- Hostile cases `refresh-*` (7) and `referrer-*` (2) pass.

### M25 step 2: results (2026-12-26)

Synchronous `XMLHttpRequest` in a window, `blob:` URLs of subresources,
and blob images that nothing names (ADR 0065).

- `send()` waits on the page thread, at most for the time that its task
  has left, through a loader handle of its own (not behind the queue of
  `fetch()` calls). The events, states and errors, and the rules for
  `timeout` and `responseType`, follow Chromium 148. A silent server ends
  the script, not the page.
- `blob:` URLs load for `img`, classic scripts, modules, `import()`,
  style sheets and fonts. The request carries the bytes; 256 MiB in
  flight for the top level and 256 MiB for all frames. A document finds
  only the URLs of its origin. A style sheet still loads if the same task
  revoked its URL (the store keeps those entries until the next task, at
  most 64 MiB and 4,096 entries).
- Blob images that nothing names go. Detached ones are packed above
  256 MiB of pixels and decoded again when needed; the image used last
  keeps its pixels.
- `fetch()` and XHR refuse `about:` URLs, as Chromium does.
- Probes `sync-xhr.json` (9 cases, 43 queries) and `blob-urls.json`
  (13 cases, 26 queries), Chromium 148 in three equal runs, run in
  `blob_sync_probe.rs`. Two departures (style sheet types; the time at
  which an image takes its blob).
- Review: no must-fix finding. Fixed: the revoked entries of a task had a
  byte bound but no count bound (a loop over tiny blobs reached 1.25 GiB;
  hostile case `blob-urls-tiny-revoke-loop-js-on`). ADR 0065 now names the
  double copy of multi-part blobs and the files of blob images outside the
  budget.
- Media from `blob:` URLs of a `Blob`, frames and `window.open()` of Blob
  URLs stay in the backlog.

### M25 step 3a: results (2026-12-26)

- `console` has all methods of the Console Standard, in Chromium 148's
  order and shape (`length` 0), also `profile`, `profileEnd` and
  `timeStamp`. Its state is bounded: 1,000 labels of at most 1,000
  characters, at most 20 group indents. `table` prints like `log`.
- `CompressionStream` and `DecompressionStream` (`deflate`,
  `deflate-raw`, `gzip`) over `flate2`, with the frames of RFC 1950 and
  1952 made in swb. Chunk sizes and messages follow Chromium 148. The
  decompressor makes one chunk of 64 KiB at a time and waits for the back
  pressure, so a decompression bomb (8 MiB to 1.3 GiB) stays at about
  150 MiB.
- `navigator.getGamepads()` gives four `null`s, in secure contexts, not in
  workers. The `Gamepad` interfaces and events are missing (backlog).
- Interpreter: element writes of arrays and element reads of typed arrays
  skip the general path (ADR 0026 section 16). `vm_bench`: typed array
  read-modify-write 458 to 363 ms and 461 to 381 ms, array writes 277 to
  241 ms, plain array reads 35.8 to 36.8 ms (+3 %).
- Probes `script-interfaces.json` and `streams-compression.json`
  (Chromium 148, three equal runs). Departures: `console.context`,
  `createTask` and `memory`; the gamepad interfaces; zlib's reason texts
  and compressed bytes (the probe compares properties).
- Review: no must-fix finding; the fast path is correct for holes,
  attributes, exotic objects and typed arrays out of bounds. Documented:
  the 128 KiB limit of gzip headers, the label bounds of `console`.
- The full check found two guards of `m22_exit.rs` (the count of the
  streams departures, the hostile cases of `streams.py`): the count is 21
  with a comment, and the new hostile cases are in `compression.py`.

### M25 step 3b: results (2026-12-26)

- Resource Timing (ADR 0066): entries of type `resource` for the loads of
  a document and for `fetch()`, XHR and `sendBeacon`, in pages and
  workers; the buffer of 250, `setResourceTimingBufferSize`,
  `clearResourceTimings` and `resourcetimingbufferfull`;
  `PerformanceObserver` with `resource`; `Server-Timing` and
  `PerformanceServerTiming`; the Timing-Allow-Origin check in the loader
  (`swb_net::Timing` on every completion).
- Measured in Chromium 148 and changed from the fork: a `fetch()` body
  makes its entry when the page has read it to the end; a `no-cors`
  response of another origin makes none; `redirect: 'manual'` gives an
  entry without details; a script or style sheet of a 404 has sizes 0;
  dynamic scripts do not block rendering.
- Thrown `DOMException`s have an own `stack`. `ResizeObserver` measures
  elements of frames; `IntersectionObserver` takes them without entries.
- Probe `resource-timing.json`: 53 cases, Chromium 148 in three equal
  runs, in `resource_timing_probe.rs`. Departures: `stack` is a data
  property; no entry for a worker's script in its owner's timeline;
  `supportedEntryTypes`; no intersection entries for a frame's element; a
  hidden frame; the type of a web font; no preload, prefetch,
  `input type=image` or `object` loads.
- Review: one must-fix, fixed: after 4,096 unread `fetch()` bodies, a body
  that the page read made no entry (now the oldest unread body loses its
  entry). Also fixed: the heap size of entries counts `serverTiming`; the
  comments that named Chrome 159 for values of Chromium 148.

### M25 step 4: results (2026-12-27)

- Rule lookup (ADR 0067): a rule is filed under the rarest class of its
  subject once its first class has 16 rules. 20,000 rules `.dir.xN` on
  2,000 elements: 1.27 s to 7 ms. The cascade does not change (the
  matched rules are sorted by their cascade key).
- `getComputedStyle` gives Chromium 148's initial value of 103 properties
  that swb does not parse; `CSS.supports`, `@supports` and the `style`
  attribute still say no.
- JPEG and PNG images (also APNG frames) turn by their Exif orientation;
  WebP does not turn, as in Chromium 148. Test images from
  `tools/make_exif_cases.py`.
- `conic-gradient()` and `repeating-conic-gradient()` paint as
  backgrounds and masks; radial and conic share `raster/ramp.rs`; mask
  layers clip to rounded `mask-clip` areas. Transition hints use the
  fork's nine-point curve: the radial probe has 27,460 equal points
  (27,318 before).
- Measured first, then on for all platforms: rounded corners clip the
  content of an `<img>` (Chromium 148 clips; 16 of 17 probe rows
  differed before), and `text-align`, `text-indent` and floats move the
  static position of an absolutely positioned box (16 of 18 cases equal).
- Probes `computed-initial.json`, `exif-orientation.json`,
  `css-conic-gradient.json`, `css-conic-gradient-style.json`,
  `img-radius-clip.json`, `static-position-align.json` (three equal runs
  each). Departures: two Exif segments; `image-orientation: none`; conic
  pixels on the start-angle line, tiles of 33.3 px, curve edges,
  `in oklab`, `currentcolor` in the computed value; static positions next
  to a float and in `rtl`.
- Snapshots: the `<img>` clip changes the screenshots of `github-swb`
  (round avatars), `videojs`, `ars-technica` and `senko-net`; the layout
  dumps of three pages lose an anonymous block box (an inline-level
  absolutely positioned box stays on its line); nothing else moves.
- Review: no must-fix finding. Fixed: a transition hint computed its curve
  for each pixel (6.5 times the time of a radial gradient without hints;
  now once per gradient: 173 to 38 ms for 1600 x 1000 px). Decision for
  the owner: a page that sets a property of the initial-value table (for
  example `scroll-behavior: smooth`) reads its initial value, not `""` as
  before (ADR 0067; Chromium gives the set value).

### M25 step 5: results (2026-12-27)

- The raster runs the composite of a layer, the copy of an opaque video
  frame and the fast path of images at whole pixels on up to 6 scoped
  threads, split by rows, for 192 Ki pixels of work or more (ADR 0044
  section 23). The pixels are those of one thread; the 418 page snapshots
  are byte equal. A canvas scaled to 2560 x 1636: 10.4 to 11.0 ms on one
  core, 3.1 ms on the threads (under load; the exit repeats the timing).
- Image bands stay off on all platforms: 3.5 to 4.3 times faster for a
  full-window image, but they change the bbc snapshots by one level
  (7,123 and 884 px) with the same score; a backlog item asks for bands
  with the pixels of one pass.
- A paused video that becomes visible between the decode of a frame and
  the update that would show it gets its pixels (ADR 0047).
- Review: no must-fix finding. Fixed: a test hook forces 4 threads, so the
  tests compare several threads with one also on a machine with one core;
  one set of timing numbers in the docs.

### M25 step 6: results (2026-12-27)

- Measurements at 0774ce63 on a quiet machine (`out/m25/exit/`): the 14
  page fixtures at least at the base; no real loss in the JS fixtures
  (js-senko-rts pixels 0.7505 to 0.9981; js-super-on-and-off-road within
  its run-to-run spread in its animated scene); the hostile set: default
  build 844 of 888 ok with the known failure `nest-div-100000` (43 need
  media or WebGL), media build 42 of 42, WebGL build 10 of 10. The timing
  of the raster on threads is in `docs/performance.md`.
- Maintenance (1757fe64): 30 of the 40 items of two reviews, `just
  snapshot` byte equal; the rest in the backlog ("M25 maintenance").
- Exit test `crates/automation/tests/m25_exit.rs`: items 4, 6, 7 and 8
  met; 1, 2, 3 and 5 met with listed departures; item 5 has the owner's
  open decision on the initial-value table. Guards: every named test, the
  356 cases of the 12 M25 probe files, 11 departure tables, 16 backlog
  lines, the 29 hostile cases of the 6 M25 files, the 5 `vm_bench` rows
  and the 14 score rows.

## M26

M26: DOM members, XML, the 2D canvas.

### M26 plan

Base: e87e0e12. The rules of M25 to M29 above apply. Works list:

1. The set values of the initial-value table (M25 review, 2026-12-27):
   `getComputedStyle` gives the value that the cascade chose for a
   property of the table when the value is one of the property's
   keywords, with the inheritance of the property, as Chromium 148 does.
   Other values keep the initial value (a departure). `CSS.supports`,
   `@supports` and `element.style` still say that swb does not know the
   property.
2. Reflected members: the obsolete members of the element interfaces
   (HTML Standard, "Obsolete features") and `ARIAMixin` (`role` and the
   `aria*` members that reflect a string) on `Element`.
3. XML documents: `createDocument()`, `new Document()`, `XMLDocument`,
   `CDATASection` nodes, `XMLSerializer`; `innerHTML` and `outerHTML`
   read as XML in an XML document; `DOMParser` parses `text/xml`,
   `application/xml`, `application/xhtml+xml` and `image/svg+xml` with a
   parser in `swb-dom` (bounded depth, entity expansion of plain text
   only, nothing loaded from the network, Chromium's error document);
   `responseXML` of `XMLHttpRequest`.
4. XPath 1.0: `document.evaluate()`, `XPathEvaluator`,
   `XPathExpression`, `XPathResult`, `createExpression()` and
   `createNSResolver()`, with limits on the text, the nesting and the
   work of one evaluation.
5. Fonts of scripts: `new FontFace()` with a URL or a buffer, the
   setters and `loaded`; `FontFaceSet` is an `EventTarget` and
   `setlike` (`add`, `delete`, `clear`, `has`, `forEach`, the events
   `loading`, `loadingdone` and `loadingerror`), without `length` and
   `item`, as in Chromium; limits on faces and bytes.
6. Custom elements and forms: customized built-in elements (`extends`,
   `is`), `ElementInternals` and form-associated custom elements
   (`setFormValue`, validity, labels, `states` with `:state()`, the
   ARIA members), `valueAsNumber`, `valueAsDate`, `stepUp()` and
   `stepDown()`, `command` and `commandfor` with `CommandEvent`.
7. Declarative shadow roots and the view: `setHTMLUnsafe()`,
   `Document.parseHTMLUnsafe()`, `getHTML()`; `checkVisibility()`,
   `scrollIntoViewIfNeeded()`, `caretRangeFromPoint()`,
   `caretPositionFromPoint()`, `x` and `y` of images; `lastModified`,
   `dir` and the body colors of `Document`.
8. 2D canvas, text and paths: `measureText()` and `TextMetrics`,
   `strokeText()` draws, the text drawing styles (`letterSpacing`,
   `wordSpacing`, `fontKerning`, `fontStretch`, `fontVariantCaps`,
   `textRendering`), `roundRect()`, `Path2D` (also from SVG path data)
   in the path members, `isPointInStroke()`, `createPattern()` and
   `CanvasPattern`.
9. 2D canvas, effects and exports: shadows, `filter` (the CSS filters of
   `swb-paint`), `toBlob()`, JPEG and WebP from `toDataURL()` and
   `toBlob()`, `createImageBitmap()` and `ImageBitmap`, `OffscreenCanvas`
   with a 2D context in windows and workers (`convertToBlob()`,
   `transferToImageBitmap()`); SVG images in `drawImage()`,
   `createPattern()` and `createImageBitmap()`.
10. Exit, as for M25 to M29 above, with hostile cases for XML (deep
    nesting, entity bombs, large attributes), XPath (deep expressions,
    large node-sets, a resolver that evaluates again), font faces (many
    faces, large buffers), element internals (many states, large
    values), declarative shadow roots (deep templates), and canvases
    (large shadows and filters, large bitmaps, many `Path2D` commands,
    export loops).

Not in M26: `transferControlToOffscreen()`, `ImageBitmap` and
`OffscreenCanvas` in messages, WebGL on an `OffscreenCanvas` and SVG
images as WebGL textures (the fork's WebGL features, not planned),
`drawImage()` of a video; the members of `window`, `navigator`, the
CSSOM and touch events of the fork's list; declarative shadow roots made
by the parser of the page.

Steps (each: `implementer`, then one `reviewer`, then the full checks in
main):

1. Works items 1 and 2 (done, results below). Fork: dc4c69c2 (the table, already in M25),
   4e721b24 (`web/idl/html-obsolete.idl`, `web/idl/aria.idl`).
2. Works item 3 (done, results below). Fork: 0d6be9d4 (`dom/src/xml.rs`, `xml/serialize.rs`,
   `web/src/dom/xml.rs`, `implementation.rs`), 39d14ac7
   (`dom/src/xml/parse.rs`, `build.rs`, `web/src/xhr.rs`), cf68aa15 and
   e68bcf2e (only `dom/src/xml/`). The fork's `dom-xml-parser.json`,
   `dom-cdata.json` and `web-xml.json` are measured again.
3. Works item 4 (done, results below). Fork: 0d6be9d4 (`dom/src/xpath/`, `web/src/xpath.rs`).
4. Works item 5 (done, results below). Fork: 0d6be9d4 (`web/src/font_loading*`,
   `style/src/font_face/script.rs`, `text/src/web/script.rs`,
   `engine/src/document/script_fonts.rs`, `fonts_api.rs`, the `setlike`
   of `swb-webidl`).
5. Works item 6, in two steps: 5a (done, results below; customized
   built-ins, `ElementInternals`, `:state()`) and 5b (done, results below;
   the control members and commands). Fork: 0d6be9d4 (`web/src/custom_elements/`,
   `dom/src/internals.rs`, `dom/src/custom.rs`, `dom/src/microsyntax.rs`,
   `web/src/html/numbers.rs`, `command.rs`, `engine/src/forms/numbers.rs`,
   `custom.rs`).
6. Works item 7 (done, results below). Fork: 0d6be9d4 (`dom/src/shadow/declarative.rs`,
   `web/src/dom/unsafe_html.rs`, `document_members.rs`,
   `web/src/caret.rs`, `engine/src/document/script_view.rs`).
7. Works item 8 (done, results below). Fork: 3c61292c (`canvas/src/text.rs`,
   `web/src/canvas_2d/`, `canvas_path2d.rs`, `layout/src/svg/path.rs`).
8. Works item 9, in two steps: 8a (done, results below; shadows, `filter`, the exports) and
   8b (done, results below; `ImageBitmap`, `OffscreenCanvas`, SVG images). Fork: 3c61292c
   (`canvas_2d/effects.rs`, `style/src/cssom/canvas_filter.rs`,
   `canvas_blob.rs`, `paint/src/canvas_export.rs`, `canvas_bitmap.rs`,
   `canvas_offscreen.rs`, `canvas_source.rs`,
   `engine/src/document/canvas_hooks.rs`, `engine/src/workers/host.rs`),
   a273dbfe (the SVG images, not the WebGL parts); of the later commits
   of these files only the 2D parts.
9. Exit (done, results below): the scores against the base, the hostile set,
   `crates/automation/tests/m26_exit.rs`, the maintenance (CLAUDE.md),
   then the owner's review.

The fork's tests `engine/tests/dom_members/*.txt` hold Chrome 159's
output, written down by hand: each step turns its pages into probe cases
and measures them in Chromium 148.

### M26 step 1: results (2026-12-27)

- `getComputedStyle` gives the keyword that a page sets to one of 60
  properties of the initial-value table, 8 prefixed names,
  `font-synthesis` and `text-emphasis`, and the CSS-wide keywords and
  `all`, with the cascade and the inheritance of each property (ADR 0067
  amendment, `style/src/set_keywords.rs`). `ComputedStyle` grows by one
  pointer; an element that sets none pays one test. Snapshots byte equal;
  the style stage of the Wikipedia fixture unchanged.
- Other values (lengths, colors, strings, lists, two keywords) still
  read the initial value: 46 of 52 measured values differ from Chromium
  148 (listed departures). `CSS.supports`, `@supports` and the CSSOM do
  not change. `image-orientation: none` now reads `none`, as in Chromium.
- The obsolete members of the element interfaces (122, with frames and
  `marquee`) and the 44 string members of `ARIAMixin` (fork 4e721b24)
  match Chromium 148 for 8 to 13 values each.
- Probes `computed-set-keywords.json` (13 cases) and
  `obsolete-members.json`, Chromium 148 in three equal runs. Hostile
  cases `set-keywords-*` (2) pass.
- Review: no must-fix finding. Fixed: `text-emphasis: red` (a color
  alone) was dropped, Chromium resets the style; `all` did not respect a
  `revert-layer` of a property in the same layer (now `all` is a
  declaration of each property; two new probe cases). The full check
  found two departure rows that changed (`image-orientation`, the members
  of `HTMLImageElement`).

### M26 step 2: results (2026-12-27)

- XML documents (ADR 0069): `createDocument()`, `new Document()`,
  `XMLDocument`, `createProcessingInstruction()`, `CDATASection` nodes;
  `XMLSerializer`; `DOMParser` for the four XML types with a parser in
  `swb-dom` (two passes, no recursion, plain-text entities only, nothing
  read from outside, Chromium's error document); `innerHTML` and its
  relatives parse XML in an XML document; `responseXML`,
  `responseType = "document"` and `send(document)`.
- The fork's 160 parser rows and 38 serializer rows give the same values
  in Chromium 148 as in Chrome 159; swb matches them but for the
  departures (internal subset, namespace errors, a depth of 512, libxml2's
  messages). The HTML serializer now ends a processing instruction with
  `?>`, as Chromium does (two departures of `vtt_tracks.rs` went).
- Probes `dom-xml.json`, `dom-xml-documents.json` (43 rows),
  `web-xhr-xml.json`, `web-xhr-send-document.json`; `web-xml.json` (M12)
  and `dom-xml-parser.json` run in tests now. Nine hostile cases
  (`xml_documents.py`) pass.
- Review: one must-fix, fixed: a partial copy of a `CDATASection` in a
  range gave a `Text`. Also fixed: a declared `UTF-16` label without a
  byte order mark decoded 8-bit bytes as UTF-16 (Chromium: UTF-8). New
  probe rows for both.

### M26 step 3: results (2026-12-27)

- XPath 1.0 (ADR 0070): `document.evaluate()`, `XPathEvaluator`,
  `XPathExpression`, `XPathResult` over the fork's parser and evaluator in
  `swb_dom::xpath`. Limits: 1 MiB of text, a nesting of 128, a tree height
  of 256, about a second of work and 64 MiB held per evaluation.
- Chromium 148's rules where they differ from XPath 1.0 (probe
  `dom-xpath.json`, 14 cases, 2,416 rows): names in HTML and XML documents,
  the order of `//name`, `number()` white space, `round(-0)`, the order of
  errors and resolver calls, `id()` and `lang()`; an iterator is invalid
  after a change of the tree of its document.
- Departures: `namespace-uri()` of a node without a namespace (Chromium:
  a null string); lone surrogates; an `Attr` without an owner as context;
  iterators after clones and control writes; the limits (Chromium has
  none and crashes at 100,000 operators). Seven hostile cases pass.
- Review: no must-fix finding. Fixed: every result started the count of
  tree changes (now only iterators); a throwing `lookupNamespaceURI`
  getter escaped `evaluate()` (Chromium reports it; new probe rows).

### M26 step 4: results (2026-12-27)

- Fonts of scripts (ADR 0051 section 13 amendment): `new FontFace()` with
  a URL or a buffer, the descriptors as Chromium 148 reads them back,
  `loaded`, `load()`, `status`; `FontFaceSet` is an `EventTarget` and a
  `setlike` with its events; the faces of scripts take part in text and
  canvas matching while they are in the set. The IDL generator knows
  `setlike`.
- Limits: 4,096 faces and 256 MiB of buffers per document, 32 MiB per
  buffer, 4,096 waiting `load()` calls.
- A missing `font-weight` or `font-style` descriptor matches as `normal`,
  also for the faces of rules (Chromium 148); snapshots byte equal.
- Probe `font-faces.json` (13 cases). Departures: `FontFaceSet` is a
  global; `calc()` descriptors read back as written; rule face objects are
  not made again after a sheet change; foreign faces in frames; `url(`
  without `)`; the parent of the iterator prototype. Six hostile cases.
- Review: no must-fix finding. Fixed in a fix round: waiting `load()`
  calls held a copy of all their faces each and every call settled all of
  them (4,096 calls: about 25 s of CPU and 260 MB; now 1.8 s and 107 MiB);
  the length check of a buffer before its copy; stale references to the
  fork's ADR and Chrome 159; one departure list.

### M26 step 5a: results (2026-12-27)

- Customized built-in elements (`extends`, `is` in the parser,
  `createElement`, clones; `is` first in `outerHTML`), `attachInternals()`
  and `ElementInternals` with form-associated custom elements (form owner,
  the callbacks in Chromium 148's order, submission, validity, labels,
  reset, fieldset `disabled`), `CustomStateSet` and `:state()` (ADR 0035
  amendment).
- Limits: 4,096 states and 1 MiB per element, 64 MiB per arena, 64 MiB of
  submission values per document.
- Probe `dom-custom-built-ins.json` (8 cases, Chromium 148); two
  departures (`extends` of `fencedframe` and `geolocation`, which swb does
  not have). Six hostile cases.
- Review: one must-fix, fixed in a fix round: a DOM change outside the
  document walked the whole subtree once a form-associated element
  existed (3.9 s for a 30,000-deep chain; now 23 ms). Also fixed: Blobs of
  a FormData value copied before the size check; a copy of the internals
  per change. Backlog: an own invalidation key for `:state()` (each change
  restyles the document).

### M26 step 5b: results (2026-12-27)

- `valueAsNumber`, `valueAsDate`, `stepUp()` and `stepDown()` on `input`
  for number, range, date, month, week, time and datetime-local, as
  Chromium 148 rounds and bounds them (ADR 0013 amendment).
- `command`, `commandfor`, `commandForElement` and `CommandEvent` with
  the six built-in commands and custom `--x` commands (ADR 0037
  amendment); a button with a command and without a valid type is a
  `button`. GitHub's `command` polyfill no longer runs (the GitHub tests
  pass).
- Probe `dom-control-members.json` (10 cases, Chromium 148). Departures:
  the type of a button after a script removes its command (9 rows);
  decimal steps of large numbers (2 rows). Four hostile cases.
- Review: no must-fix or should-fix finding; the nits fixed.

### M26 step 6: results (2026-12-27)

- `setHTMLUnsafe()`, `Document.parseHTMLUnsafe()` and `getHTML()` with
  declarative shadow roots (ADR 0036 amendment); `checkVisibility()`,
  `scrollIntoViewIfNeeded()`, `caretRangeFromPoint()`,
  `caretPositionFromPoint()`, `CaretPosition`, `x` and `y` of images;
  `Document.lastModified`, `dir` and the body colors.
- Probe `dom-view-members.json` (8 cases, 364 rows, Chromium 148).
  Departures: `lastModified` ignores the header; the carets only in the
  window's document, with a cap of 4,096 children per level; an `area` in
  `checkVisibility()`; `setHTMLUnsafe()` in XML documents; and others in
  ADR 0036. Four hostile cases.
- Review: no must-fix or should-fix finding; the nits fixed.

### M26 step 7: results (2026-12-27)

- 2D canvas text and paths (ADR 0071): `measureText` and `TextMetrics`,
  `strokeText`, the text drawing styles and `lang`, `roundRect`,
  `Path2D` (SVG path data, `addPath`, at most 2^20 commands) in the path
  members, `isPointInStroke`, `createPattern` and `CanvasPattern` with the
  taint of other origins' images.
- The `top`, `middle` and `bottom` baselines use the OS/2 typographic em
  box, as Chromium's do (sans and serif `top` were 1 to 2 px off).
- Probe `canvas-2d-text-paths.json` (26 cases, Chromium 148) with a
  tolerance file; departures in ADR 0071. Seven hostile cases.
- Review: no must-fix finding. Fixed in a fix round: `addPath` of a full
  path to itself copied it (109 MB per call); `ex` and `ch` spacing were
  half the font size; the measured cause of the stroke coverage tolerance
  (Chromium rounds coverage up and combines overlapping half-covered
  edges); the spacing clamp of 1e6 px listed.

### M26 step 8a: results (2026-12-28)

- 2D canvas shadows and `filter` (ADR 0071 sections 5 and 7): a draw
  with an effect runs on a layer of the shape's window (the fork's
  design), filtered, then the shadow from its alpha, then the layer;
  draws without effects keep the old path. `toBlob` and the JPEG and
  WebP files of `toDataURL` and `toBlob` (section 6; WebP is lossless).
- Measured in Chromium 148 and different from the fork: the blur is a
  Gaussian (the fork's box blurs blurred nothing below a deviation of
  1.6); `shadowBlur` and the offsets are `float`s; the `em` of a filter
  is the size of the context's `font`; the getter returns the string as
  set.
- Probe `canvas-2d-effects.json` (11 cases) with a tolerance file.
  Departures: the blur of thin shapes (cause unknown, backlog), JPEG
  without chroma subsampling, lossless WebP, no taint for
  `drop-shadow(currentcolor)`. Five hostile cases.
- Review: no code finding. Fixed: the blur of the kernel is charged per
  tap (it was 14 units a pixel for up to 98 taps); the docs (a broken
  table row, release timings, the WebP side limit, the heap that holds
  waiting blobs).

### M26 step 8b: results (2026-12-28)

- `createImageBitmap` and `ImageBitmap` in windows and workers (canvases,
  images, `ImageData`, `Blob`s, bitmaps, offscreen canvases; crop, resize,
  flip, the Exif orientation), `OffscreenCanvas` with the 2D context of
  steps 7 and 8a in windows and dedicated workers (`convertToBlob`,
  `transferToImageBitmap`), and SVG images in `drawImage`,
  `createPattern` and `createImageBitmap`, drawn at the size that the
  call needs (ADR 0071 sections 8 to 10, ADR 0051 amendment).
- Workers draw text with the system fonts. All workers of a page share
  one canvas budget of 512 MiB. `new Image().width` is the natural size.
- Probe `canvas-2d-bitmaps.json` (16 cases, Chromium 148). Departures:
  the percentages of an SVG without a size (usvg), text in SVG images, no
  CORS request for `<img crossorigin>`, bitmaps of SVGs past swb's bitmap
  limits, no `postMessage` of bitmaps and canvases. Seven hostile cases.
- Review: one must-fix, fixed in a fix round: each worker had its own
  canvas budget (12 workers reached 6.3 GB; now 0.6 GB). Also fixed: the
  bitmap of a whole SVG image had the capped size of its render. Backlog:
  each worker that draws text loads its own system fonts (about 6 MiB).

### M26 exit: results (2026-12-28)

- Measured at 76f0820a (`out/m26/exit/`): the 14 page fixtures equal the
  base (the M25 exit); the 17 JavaScript fixtures equal or higher; the
  hostile set passes in the default (945 cases: 900 ok, the known failure
  `nest-div-100000`, 43 skipped; `pointer-lock-motion` failed once under
  load, 3 of 3 alone), media (42) and WebGL (10) builds.
- Maintenance (9d6e45a8): two read-only reviews, 20 cleanups that change
  no behaviour, `just snapshot` byte equal; the rest in the backlog ("M26
  maintenance, not applied" and four behaviour items).
- The exit test `crates/automation/tests/m26_exit.rs` records the verdicts
  of the 10 works items: items 2 and 10 met, the others met with listed
  departures. It pins the 15 probe files of M26 (128 cases), the departure
  tables (the seven tests whose departures are code assert their row
  counts), the 57 hostile cases of the 10 new hostile files, and the
  scores.

## M27

M27: editing and sockets.

### M27 plan

Base: 4ca064b1 (the M26 exit); the scores of the exit are those of the
M26 exit measurements. The rules of M25 to M29 above apply. Works list:

1. The probe tool gets sockets. Its case server answers WebSocket
   handshakes on both origins, with the framing of RFC 6455 written on
   the Python standard library (no new package). A case gives a script
   for each socket path: accept, with a subprotocol, or refuse with a
   status; text, binary, fragmented and ping frames after delays; echo;
   a close frame with a code and a reason; the end of TCP without a close
   frame; no answer. The log of a case has the request headers of the
   handshake and the frames that the server received. Event streams: a
   resource can give a different answer to each request, and the log
   keeps `Last-Event-ID`. The Chrome 159 values of the fork
   (`engine/tests/sockets.rs`) become probe cases for `WebSocket`,
   `EventSource` and `BroadcastChannel`, measured in Chromium 148.
2. `WebSocket` in windows and workers: the handshake in `swb-net` on a
   connection of its own, with the TLS settings, the proxy (`CONNECT`)
   and the cookie rules of the HTTP client, and `Origin`; the frames of
   `tungstenite` (already a dependency); one pump thread with `poll()`
   for all open sockets; `binaryType`, `bufferedAmount`, `protocol`,
   `extensions` (always empty), `CloseEvent`. Chromium's rules: the bad
   ports of Fetch, a `SyntaxError` for a URL with a fragment, `http:` and
   `https:` URLs allowed, a `SecurityError` for `ws:` in an `https:`
   page except on loopback addresses. The limits of the fork: 64 sockets
   for a page with its workers, 128 for the process, 6 handshakes of a
   page at a time, 64 MiB for a message, 4 MiB of messages that wait for
   the page per socket, budgets for all sockets of a page, a time limit
   for each phase. The collector frees a socket only when no listener
   can hear it; the sockets of a document that goes end with the code
   1001. A page without a live network (replays, tests) gets a failed
   connection: `error`, then `close` with 1006. Tests never use the
   network: a local test server.
3. `EventSource` and `BroadcastChannel` in windows and workers.
   `EventSource` reads its stream as the body of a `fetch()` in parts
   (ADR 0058 section 5): the event-stream parser, reconnection, `retry`
   (100 ms to a day), `Last-Event-ID` without a preflight,
   `withCredentials` and CORS, the end on another status than 200 or
   another type; limits (256 open objects of a runtime, 64 MiB for an
   event). `BroadcastChannel` is an entry of the port hub, found by the
   storage key and the name: messages between the documents and workers
   of a page, with structured clone, `close()` and `messageerror`.
4. Editable content, the core: `contenteditable` (`true`, `false`,
   `plaintext-only`) and `designMode`; the editing host, with focus; the
   caret, painted at the selection; typing, Enter, Shift+Enter,
   Backspace, Delete, deletion by words (Ctrl+Backspace and
   Ctrl+Delete), the replacement of a selection, Enter in lists,
   headings, quotes and `pre`; white space as Chromium writes it; undo
   and redo by keys (Ctrl+Z, Ctrl+Shift+Z, Ctrl+Y) with limits on the
   history, also in text controls. The events `beforeinput` (with
   `getTargetRanges()`), `textInput`, `input`, the mutation records and
   `selectionchange` in Chromium's order. The edits change the DOM only
   through the functions that scripts use. The keys are those of Linux;
   the fork's macOS keys are not taken.
5. `document.execCommand()`: the formatting commands (also with
   `styleWithCSS`), lists, `indent` and `outdent`, the `justify`
   commands, `formatBlock`, `createLink` and `unlink`, the insert
   commands (`insertText`, `insertHTML`, `insertImage`,
   `insertParagraph`, `insertLineBreak`, `insertHorizontalRule`),
   `delete` and `forwardDelete`, `selectAll`, `removeFormat`, `undo` and
   `redo`, `copy` and `cut`, `defaultParagraphSeparator`;
   `queryCommandState()`, `queryCommandValue()`,
   `queryCommandEnabled()`, `queryCommandIndeterm()` and
   `queryCommandSupported()`; Ctrl+B, Ctrl+I and Ctrl+U. A command fires
   only `input`, at once; a command in a listener of a command returns
   false.
6. Motion, the clipboard and compositions: `Selection.modify()` and the
   caret keys in editable content (the arrows, Ctrl with the arrows,
   Home, End, Ctrl+Home, Ctrl+End, Shift to extend); `copy`, `cut` and
   `paste` as `ClipboardEvent` with a `DataTransfer` (`getData()`,
   `setData()`, `clearData()`, `types`) in editable content and text
   controls; a paste of markup keeps only what the fork's lists allow
   (elements, attributes, URL schemes, `style` properties); the GUI
   reads text and markup from the system clipboard and writes text.
   Compositions: `CompositionEvent`, the steps of a composition in the
   engine, an automation step for them, and the input method of the GUI
   (winit's `Ime` events) when the focus is in editable content.
7. Exit, as for M25 to M29 above, with hostile cases for sockets (many
   sockets, a server that floods, a page that does not take its
   messages, large messages, handshakes without an answer, many closes,
   reconnections with `retry` 100 ms, short events after a long ID,
   `BroadcastChannel` messages between many workers) and for editing
   (typing in 100 000 elements, commands on 20 000 elements, deep trees,
   a long undo history, large or hostile markup in a paste,
   `Selection.modify()` in a loop, `beforeinput` listeners that change
   the document).

Not in M27: `permessage-deflate`, `WebSocketStream`, SOCKS and HTTPS
proxies for sockets, a race between IPv6 and IPv4 addresses, the mixed
content check of other origins than the page's, `BroadcastChannel`
between pages and processes, drag and drop, spell checking, the handles
of tables and images, a blinking caret, `navigator.clipboard` (stays
closed, ADR 0028), `DataTransfer.items` and `files`, `execCommand("paste")`,
the macOS keys.

Steps (each: `implementer`, then one `reviewer`, then the full checks in
main):

1. Works item 1 (done, results below). Only `tools/`. Fork: 9c082ed4 (the values of
   `engine/tests/sockets.rs`; the fork has no socket server in the
   probe tool).
2. Works item 2 (done, results below). Fork: 9c082ed4 (`net/src/websocket/`,
   `web/src/web_socket.rs`, `web/src/live_table.rs`,
   `engine/tests/sockets.rs` and `sockets/server.rs`, the changes of
   `net/src/loader.rs`, `network/http.rs`, `web/src/runtime.rs`,
   `engine/src/page/agents.rs`, `engine/src/workers/`), 6dba543a and
   86acd459 (only these files).
3. Works item 3 (done, results below). Fork: 9c082ed4 (`web/src/event_source.rs`,
   `broadcast_channel.rs`, `message_port/channels.rs`, `hub.rs`).
4. Works item 4 (done in one step, results below), in two steps if the implementer hands back a part:
   4a (typing, Enter, deletion, the events) and 4b (undo, text controls).
   Fork: 7fc3005c (`engine/src/editing/` without `commands.rs`,
   `style.rs`, `motion.rs`, `html.rs` and `clean.rs`;
   `engine/src/page/editing.rs`, `engine/src/edit.rs`,
   `web/src/editing/mod.rs`, `user.rs`; its changes of `dom/src/tree.rs`,
   `engine/src/selection.rs`, `focus.rs`, the display list and `ua.css`),
   c830ee81 (the parts of `page/editing.rs` that are not macOS's). The
   fork's cases (`engine/tests/editing/*.json`, measured in Chrome 159 on
   macOS) become probe cases with key steps, measured in Chromium 148 on
   Linux.
5. Works item 5 (done, results below). Fork: 7fc3005c (`editing/commands.rs`, `style.rs`,
   `web/src/editing/commands.rs`), e03fbc72 (`commands.rs`).
6. Works item 6 (done, results below). Fork: 7fc3005c (`editing/motion.rs`, `html.rs`,
   `clean.rs`, `web/src/editing/data_transfer.rs`, `idl/clipboard.idl`,
   the parts of `swb/src/gui/mod.rs` that are not macOS's), 0d6be9d4
   (`clean.rs`), c830ee81 (the compositions).
7. Exit (done, results below): first the exit-test helpers move into the shared guards
   (backlog), then the scores against the base, the hostile set,
   `crates/automation/tests/m27_exit.rs`, the maintenance (CLAUDE.md),
   then the owner's review.

### M27 step 1: results (2026-12-28)

- The case server of the probe tool answers WebSocket handshakes on both
  origins (`tools/swbtools/probe_socket.py`, RFC 6455 on the Python
  standard library) with a script for each socket resource (messages,
  fragments, pings, echo, waits, close, the end of TCP, invalid frames,
  raw bytes, refusals, subprotocol choices) and logs the handshake and
  the client's frames. A resource can give a different answer to each
  request (`answers`) and keep a body open (`hold_ms`); `Last-Event-ID`
  is a logged header.
- Probe files, Chromium 148, three equal runs: `websocket.json` (31
  cases), `event-source.json` (18), `broadcast-channel.json` (19). No
  value differs from the fork's Chrome 159 values; the files add
  handshake failures, invalid frames and their close codes, the parsing
  and reconnection rules of event streams, CORS, and the structured clone
  of channels. Not measurable: `ws:` from an `https:` page (the case
  server has no TLS; step 2 keeps the fork's rule), `BroadcastChannel`
  between tabs, `messageerror`.
- Review: no must-fix. Fixed: a message of many frames has the 16 MiB cap
  too and the log of a connection keeps at most 1,000 frames; a stray
  continuation or a data frame inside a message closes with 1002;
  `close()` joins the threads of held bodies; the delays of answers are
  documented. 69 tests in `tools/tests/test_probe_socket.py`.

### M27 step 2: results (2026-12-28)

- `WebSocket` and `CloseEvent` in windows and dedicated workers (ADR
  0072): the handshake in `swb-net` with the HTTP client's TLS, proxy and
  cookie rules; dials on short-lived threads, one pump thread with
  `poll()` for all open sockets; the limits of the fork, restated for
  Linux's limit of open files. A fetcher without a network (replays,
  tests) gets `error`, then `close` with 1006, in the next task.
- The 31 cases of `websocket.json` run in swb against a Rust version of
  the probe tool's socket server and match Chromium 148 but for three
  departures: `permessage-deflate`, a host with a space, the close frame
  for the codes 1005 and 999. Measured and changed from the fork: no
  `Accept-Language`, a connecting socket ends within 30 ms of `close()`,
  Chromium's reasons in the 1002 close frame for broken frames.
- The 1.fm page's Socket.IO client ends with `websocket error` in the
  replay, as in Chromium's. Eight hostile cases (`sockets.py`).
- Review: no must-fix. Fixed: the writes of a socket have the 256 KiB
  bound of a turn too; the Rust test server got the step 1 review fixes;
  the 1.fm test ignores only the two known console lines; ADR 0072 states
  the resolver look-up that cannot be stopped.

### M27 step 3: results (2026-12-28)

- `EventSource` (ADR 0072 section 8): the stream is the body of a
  `fetch()` in parts; the parser of HTML §9.2, reconnection with `retry`
  and `Last-Event-ID` (no preflight), the end on another status, type or
  charset and on a CORS failure; limits of 256 objects, 32 streams of a
  page, 64 MiB for an event.
- `BroadcastChannel` (section 9): an entry of the port hub by storage key
  and name, between the documents, frames and workers of a page; not
  between pages.
- The 18 cases of `event-source.json` and the 19 of
  `broadcast-channel.json` match Chromium 148 but for three departures
  (an `error` at the object of a removed frame, the geometry interfaces
  in the clone, a lone surrogate in a name). Measured and not in the
  fork: a charset other than UTF-8 ends the stream. Six hostile cases.
- Review: one must-fix (the build: step 2's review had removed a method
  that this step calls). Fixed: a broadcast reaches all receivers or
  none when the budget cannot hold a copy for each. Known gap (backlog):
  a closed stream keeps its connection until the server sends or closes.

### M27 step 4: results (2026-12-28)

- Editable content (ADR 0073): `contenteditable` and `designMode` hosts
  with focus and a caret; typing, Enter, deletion by characters and
  words, lists, headings, quotes, `pre`, plain-text hosts; the events in
  Chromium 148's order; the core commands of `execCommand`; undo in
  hosts and text controls. Undo came in the same step (no 4b).
- Probe files measured in Chromium 148 on Linux: `editing-typing.json`
  (664 cases), `-hosts` (45), `-events` (18), `-focus` (10), `-design`
  (5). 4 typing cases differ from the fork's Chrome 159 values; 69
  departures with reasons (the largest groups: an outer `div` that
  Chromium unwraps, a non-editable block in the selection, the line
  above a selection). Not done: `caret-color` (backlog).
- Review: no must-fix. Fixed: `designMode` in the style system (every
  element matches `:read-write`, also under `contenteditable=false`), the
  departure reasons, the fork's numbers in comments, macOS key names in
  the cases.

### M27 step 5: results (2026-12-28)

- `execCommand` (ADR 0073 sections 7 to 9): the formatting, block, link
  and insert commands, `selectAll` and `unselect`, the five
  `queryCommand*` methods, Ctrl+B/I/U. `insertHTML` came with this step
  (the fork's `html.rs`); `copy` and `cut` wait for step 6.
- Probe files measured in Chromium 148: `editing-commands.json` (644
  cases; the fork's 204 have the same value as in Chrome 159),
  `-queries` (129), `-format-events` (29), `-html` (37). Measured and
  different from the fork: a command that changes nothing still fires
  `input`; a mixed selection is indeterminate and toggling it applies
  the style; `insertHTML` drops `style`, `link`, `meta`, `title`, `base`.
- Review: two must-fix (the stale checks of two departure tables, reasons
  without values). Fixed with them: a node leak per `insertImage` or
  `insertHorizontalRule` call, `outdent` (quadratic), the cost of
  `indent` stated (linear per call in the depth; the time limit stops a
  loop).

### M27 step 6: results (2026-12-28)

- `Selection.modify()` and the caret keys of Linux, presses in hosts
  (ADR 0073 section 10); `copy`, `cut` and `paste` with `DataTransfer` and
  the allow-lists of a paste (section 11); compositions with the events
  of Chromium 148 and winit's `Ime` events in the window (sections 12
  and 13). The page has its own clipboard: in memory in tests and
  headless runs, the system's in the window.
- Probe files measured in Chromium 148: `editing-motion.json` (137
  cases), `-clipboard` (118), `-compose` (46); 55 departures with values.
  Measured: Chromium moves from the focus of the selection; Ctrl+Up and
  Ctrl+Down step by paragraphs on Linux; a paste keeps `id` and
  `text-shadow` and drops `contenteditable=true`.
- Review: no must-fix. Fixed: one system clipboard handle in the window
  (two could conflict on X11), the reasons, the cost of a motion step
  (linear in the paragraph's text) with a hostile case, a cap of 1,024
  types in a `DataTransfer`. No input method was available on Xvfb: the
  `Ime` path has no window test.

### M27 exit: results (2026-12-29)

- Measured at f8377da9 (`out/m27/exit/`): the 14 page fixtures equal the
  base (the M26 exit); the 17 JavaScript fixtures equal or higher but for
  two that vary at the base too: js-senko-rts is bimodal (pixels about
  0.75 or about 0.998; 4 of 6 runs low at the base 4ca064b1, 6 of 9 at
  f8377da9; backlog) and js-super-on-and-off-road within its known
  spread; the hostile set passes in the default (979 cases: 935 ok, the
  known failure `nest-div-100000`, 43 skipped), media (42) and WebGL (10)
  builds.
- Maintenance (the commit before the exit test): two read-only reviews,
  cleanups that change no behaviour, `just snapshot` byte equal (418
  files); the rest in the backlog ("(M27 maintenance)").
- The exit test `crates/automation/tests/m27_exit.rs` records the
  verdicts of the 7 works items: items 1 and 7 met, the others met with
  listed departures. It pins the 15 probe files of M27 (1,950 cases), the
  departure tables, the 34 hostile cases of the 5 new hostile files, the
  backlog lines and the scores. The exit-test helpers of M24 to M26 are
  shared now (`crates/engine/tests/common/exit_guards.rs`).

## M28

M28: CSS and rendering.

### M28 plan

Base: 6f155a35 (the M27 exit). The scores of the base are those of the
M27 exit measurements (f8377da9; the maintenance after them changed no
rendering, `just snapshot` byte equal). The rules of M25 to M29 above
apply. Works list:

1. CSS nesting and its CSSOM ([CSS Nesting
   1](https://drafts.csswg.org/css-nesting-1/)): style rules in style
   rules, `&` at any place in a selector, nested selectors that start
   with a combinator, the conditional group rules and `@layer` in style
   rules, declarations after nested rules (`CSSNestedDeclarations`), the
   specificity of `&` as that of `:is()`; the CSSOM: `cssRules`,
   `insertRule()` and `deleteRule()` of `CSSStyleRule`, `selectorText`
   and `cssText` with nested rules, and changes by scripts. The stylist
   replaces `&` with the compounds of the parent where the result means
   the same (so the lookup tables and the ancestor filter still apply),
   else with `:is()` of the parent; the size of the result has a cap,
   with a warning. The fork's 24 sheets and the changes by scripts (Chrome
   159) become probe cases. Hostile cases: deep nesting, `&` that
   multiplies the selectors at each level, many nested rules.
2. The scroll moves pixels: a scroll of the viewport moves the pixels of
   the last frame and draws only the strips that it exposes, the fixed
   and sticky boxes and what the edge of the viewport cuts. The rule:
   each frame after a scroll equals a full raster of that frame, pixel
   for pixel. The damage oracle of the tests stays exact (the fork allows
   1 % of the pixels off by 2 levels and 8 pixels off by 16 after a
   scroll). A move is used only at an equal scale and by whole device
   pixels; other scrolls get a full raster. The fork's faster full
   rasters (rounded borders composite only their four bands, region
   rasters skip the layers outside their parts) come too if they keep the
   pixels equal. Measurements: the time of a wheel step at scales 1 and 2
   on the Wikipedia, GitHub and BBC fixtures with the GUI latency tool
   (the fork: 5.1 to 3.2 ms on Wikipedia and 21.8 to 7.4 ms on GitHub at
   scale 2). If exact pixels cannot be reached, the step stays on the
   branch `m28-scroll-blit`, a release build of it goes to
   `out/m28/scroll-blit/`, and the owner looks at it at the review (if
   they accept the differences, the rules of the oracle change). The
   later steps do not depend on this step.
3. The Web Animations API ([Web Animations
   1](https://drafts.csswg.org/web-animations-1/)): `Element.animate()`;
   the constructors of `Animation`, `KeyframeEffect`, `DocumentTimeline`
   and `AnimationPlaybackEvent`; all methods of `Animation` (`play()`,
   `pause()`, `finish()`, `cancel()`, `reverse()`,
   `updatePlaybackRate()`, `commitStyles()`, `persist()`), `ready` and
   `finished`; `updateTiming()`, `getTiming()`, `getComputedTiming()`
   (with `overallProgress` of level 2), `setKeyframes()` and
   `getKeyframes()` in both forms of keyframes; `composite` with `add`
   and `accumulate`; the events `finish`, `cancel` and `remove` with
   their handlers; the removal of replaced animations. swb has
   `getAnimations()` and a part of `Animation` since M13 (ADR 0044). The
   animations of scripts are records of the same set as the CSS
   animations: one timeline, one frame schedule, the composited layers
   of `opacity` and `transform`, the record limit of ADR 0044 section
   11 for all records; an idle or finished record costs no time. Each
   animated property gets the stack of its effects; an implicit keyframe
   takes the value below it (this corrects a case of two CSS animations
   of one property, measured). Transitions do not see the effects of
   scripts. The fork's 55 cases become probe cases (queries that seek;
   real time for the events). Hostile cases: 100,000 calls of
   `animate()`, many keyframes and properties, extreme rates and
   iteration counts, `commitStyles()` in a loop, `finish` listeners that
   start animations.
4. `aspect-ratio` on form controls and on flex and grid containers:
   buttons follow it in both axes, the other controls in their height; a
   flex or grid container with a ratio grows to its content as a block
   does. The fork's 23 cases become probe cases. The backlog items of
   `aspect-ratio` on boxes that are not replaced are checked against the
   new cases.
5. The second set of CSS properties, the small ones: properties that few
   elements set live in shared records (a style without them pays two
   pointers; the memory of the styles of the page fixtures is measured
   before and after); `caret-color` (text fields and editable content;
   backlog of M27), `scrollbar-color` (the thumb of the scroll
   indicators), `text-align-last`, `quotes` with nested levels of the
   quotation marks, `paint-order` on text, `background-blend-mode` (the
   groups of `mix-blend-mode`, ADR 0043). Parsed and computed, without an
   effect: `scrollbar-gutter`, `break-before`, `break-after`,
   `break-inside` with the `page-break-*` names, `orphans`, `widows`,
   `print-color-adjust`, `text-rendering`, `font-optical-sizing`,
   `forced-color-adjust`. A property that gets a value leaves the
   initial-value table of M25.
6. `border-image` and `-webkit-border-image`: the longhands and the
   shorthand (`border` resets them), images and gradients as the source,
   one display item of nine parts from the scaled image, with `stretch`,
   `repeat`, `round` and `space`. The parts are counted only in the
   visible part, with a cap. Hostile cases: slices of 0, huge widths,
   tiny images with `repeat`.
7. 3D transforms: all 3D functions, `perspective` and
   `perspective-origin`, `transform-style: preserve-3d`,
   `backface-visibility`, the interpolation of 3D matrices, hit testing,
   `matrix3d()` in `getComputedStyle`. The planes of a 3D context are
   painted in the order of the depth of their centres; a plane with a
   perspective is a layer drawn with an inverse map and bilinear samples;
   the part of a box behind the eye is cut; affine matrices keep the
   paths that they have now. Hostile cases: deep `preserve-3d` trees,
   many planes, matrices that are almost singular, a perspective of 1 px.
8. Smooth scrolling: `scroll-behavior`, `behavior: "smooth"` in
   `scrollTo()`, `scrollBy()` and `scrollIntoView()`, links to fragments,
   the history; the event `scrollend`. The curve and the duration are
   those of Chromium 148, measured with samples in animation frames (the
   fork: `sqrt(d) / 60` s, at most 1.5 s, `cubic-bezier(0.4, 0, 0, 1)`).
   Whether Chromium 148 on Linux animates the steps of the wheel and of
   the keys is measured with the window cases of the probe tool
   (`xwheel`, `xkey`); if it does, the GUI does it too (a decision for
   the owner's review).
9. Scroll snap: `scroll-snap-type`, `scroll-snap-align`,
   `scroll-snap-stop`, `scroll-padding` and `scroll-margin`, with the
   choices of Chromium 148 that the specification leaves open (the fork's
   measurements: the nearest position wins, an area larger than the port
   gives all positions in which it covers the port, `proximity` reaches a
   third of the port, a scroll by a delta goes in its direction, after a
   wheel gesture the container moves to the nearest position, a key goes
   to the next position). A new layout keeps the container on its
   element. Documents without a snap container pay nothing. The window
   cases measure the wheel. Hostile cases: 100,000 snap areas, nested
   snap containers, a layout change in each frame.
10. Exit, as for M25 to M29 above. The owner tries smooth scrolling,
    scroll snap and the scroll that moves pixels (or its build, see item
    2) in the GUI.

Not in M28: tiles and a compositor thread; planes of a 3D context that
cross (they are not split); `zoom`, `text-emphasis`, `shape-outside`,
`image-orientation: none`; `iterationComposite` and
`animation-composition`; scroll-driven animations; `overscroll-behavior`;
the phases of the macOS trackpad; multi-column layout (M29). The fork's
departures from Chrome 159 are measured again: a departure that Chromium
148 does not show is fixed.

ADRs: 0074 (CSS nesting), 0075 (the scroll that moves pixels, after the
damage sections of ADR 0044), 0076 (the Web Animations API), 0077 (the
second set, items 4 to 9; amends ADR 0016 and ADR 0019).

Steps (each: an implementer, then one `reviewer`, then the full checks in
main). Each step also takes the fork's later changes of its files up to
the pin.

Steps 2 and 4 change other crates than step 1 (step 2: `paint`, the frame
damage of `engine`, the GUI; step 4: `layout`), so their implementers ran
beside step 1 and beside each other (CLAUDE.md: changes in crates that
the plan names as separate). Step 3a changes `style` and `web` as step 1
does and started on top of step 1's patch.

1. Works item 1 (done, results below), `implementer`. Fork: d790de38 (`css/src/selector/nesting.rs`,
   `parser.rs`, `stylist.rs`, `style/src/cssom/sheet.rs`,
   `engine/tests/css_nesting`), without its Fetch Metadata part (M25).
2. Works item 2 (done, exact; results below), `implementer-hard`. Fork: f32455ba
   (`paint/src/damage/scroll.rs`, `engine/src/document/frame_damage.rs`,
   `paint/src/raster.rs`, `engine/tests/common/damage.rs` without its
   tolerance). M24 changed `frame_damage.rs` and `pipeline.rs` too.
3. Works item 3 in two steps (done, results below). 3a, `implementer-hard`: the records of
   scripts, the effect stack, `animate()`, `KeyframeEffect`, the timing.
   3b, `implementer`: the other methods, the constructors, the events and
   the removal. Fork: 0f84f148 (`style/src/animation/records/script.rs`,
   `script_keyframes.rs`, `cascade/animated.rs`, `web/src/animations/`,
   `web/src/host.rs`, `engine/tests/script_animations`).
4. Works item 4 (done, results below), `implementer`. Fork: dc4c69c2 (the parts of
   `layout/src/aspect.rs`, `block.rs`, `flex.rs` and grid;
   `cssom/resolved/initial.rs` came in M25).
5. Works item 5 (done, results below), `implementer`. Fork: e03fbc72
   (`style/src/properties/rare.rs`, `ids.rs`, `values/keywords.rs`,
   `counters.rs`, `content.rs`, `paint/src/background.rs`,
   `scroll_indicator.rs`, `layout/src/inline/lines.rs`, the caret).
6. Works item 6 (done, results below), `implementer`. Fork: e03fbc72
   (`style/src/properties/border_image.rs`, `values/border_image.rs`,
   `paint/src/border_image.rs`, `raster/border_image.rs`,
   `engine/tests/border_image.rs` with its data).
7. Works item 7 (done, results below), `implementer-hard`. Fork: e03fbc72
   (`style/src/values/matrix4.rs`, `properties/transform.rs`,
   `values/transform.rs`, `animation/interpolate/transform.rs`,
   `layout/src/geom.rs`, `fragment.rs`, `positioned.rs`,
   `paint/src/raster/transform_layer.rs`, `display_list/builder/layers.rs`,
   `engine/tests/transforms_3d.rs`).
8. Works item 8 (done, results below), `implementer`. Fork: e03fbc72
   (`engine/src/scroll_animation.rs`, `document/scrolling.rs`,
   `page/scroll.rs`, `page/rendering_update.rs`, `scrollers.rs`,
   `web/src/cssom_view.rs`, `engine/tests/smooth_scrolling.rs`).
9. Works item 9 (done, results below), `implementer`. Fork: e03fbc72 (`layout/src/snap.rs`,
   `engine/src/snap.rs`, the snap cases of `smooth_scrolling.rs`,
   `swb/src/gui/input_batch.rs` without the macOS phases).
10. Exit (done, results below): the scores against the base, the hostile set,
    `crates/automation/tests/m28_exit.rs`, the maintenance (CLAUDE.md),
    the owner's tries in the GUI, then the owner's review.

### M28 step 1: results (2026-12-29)

- CSS nesting (ADR 0074): style rules in style rules, `&` at any place,
  nested selectors with a leading combinator or without `&`, `@media`,
  `@supports`, `@container` and `@layer` in style rules,
  `CSSNestedDeclarations`; the CSSOM with `CSSStyleRule.cssRules`,
  `insertRule()` and `deleteRule()`, `selectorText` and `cssText` with
  `&`. The parser keeps `&`; the stylist resolves it when it collects the
  rules (the compounds of a parent of one selector for a leftmost `&`,
  else `:is()`), with caps of 2^14 components for a list and 2^18 for a
  stylist. A top-level `&` is `:scope` with specificity 0.
- `css-nesting.json`: 216 cases (439 rows), the fork's 24 sheets and
  script changes and the points that they lack; swb matches Chromium 148
  but for 6 departure rows (the error recovery of `insertRule` with a
  stray `}`; `getComputedStyle` of `::first-line` and `::selection`,
  which differs without nesting too; both in the backlog). Changed from
  the fork: `insertRule` of an `@layer` block into a style rule throws
  `HierarchyRequestError`, as in Chromium 148. The nesting case of
  `github-css.json` matches now.
- Four hostile cases (`css_nesting.py`): at most 0.8 s and 272 MiB. Cost
  on pages without nesting: the style sheet stage of the GitHub fixture
  +2.2 %, the style stage +1 %.
- Review: no must-fix. Fixed: the two backlog items of the departures,
  two doc comments.

### M28 step 2: results (2026-12-29)

- A scroll of the viewport by whole device px moves the pixels of the
  last frame and draws only what differs (ADR 0075). Exact: each frame
  after a scroll equals a full raster byte for byte; the damage oracle
  has no tolerance. The raster subtracts the scroll offset after scaling,
  rounds halves up and draws linear gradients in bands of 256 device rows
  of the page; the damage adds what the raster cannot draw alike at the
  two offsets (paths whose coordinates cross a power of two, images at
  other scales than powers of two, strokes in device px, transforms that
  are not translations, masks, frames, the bottom band of a rounded
  border with its top band).
- The gradient bands change 4 snapshot files by at most 2 levels
  (videojs, senko-rts, a video sizing layout); the pixel scores count
  differences above 32 levels.
- A wheel step (median, empty raster caches): github-swb 5.7 to 3.5 ms at
  scale 1 and 16.3 to 9.0 ms at scale 2; Wikipedia and BBC about equal
  (BBC's fixed layer covers the viewport, so each step is a full raster).
  The first step at the top of github-swb is 0.5 ms slower than a full
  raster (backlog).
- Review: no must-fix. Fixed: oracle sessions of images, canvases and
  view changes between scrolls, random scrolls at offsets near 256 and
  4096 (they found the rounded-border case: 2 frames of 30,000), the walk
  stops at three quarters of the viewport, the bench starts both stages
  with empty caches.

### M28 step 3a: results (2026-12-29)

- `Element.animate()` and the model of the animations of scripts (ADR
  0076): records of the same set as the CSS animations (one timeline,
  one frame schedule, the composited layers, the record limit), resting
  records that cost no update, the effect stack of each property with
  `replace`, `add` and `accumulate`, implicit keyframes that take the
  value below (this corrects a case of two CSS animations, measured),
  transitions that do not see the effects of scripts.
- `web-animations.json`: the fork's 55 rows give the fork's Chrome 159
  values in Chromium 148 too; with 19 rows of this step, 44 rows match,
  2 are departures (`cssOffset`; the composite order of a CSS animation
  that the next style change creates, for the owner's review) and 28
  wait for step 3b.
- A fix of the fork's model: a CSS animation or transition that a script
  moves to another phase asks for the next update (its end event waited
  for an unrelated one).
- Five hostile cases (`web_animations.py`): at most 1.7 s and 469 MiB.
  Cost: the animation stage of a stress page (2,000 elements with 2 CSS
  animations each) within the noise of the base after the review's fast
  path.
- Review: no must-fix. Fixed: the fast path, a check that each listed
  row exists, the departure's reason, a comment, a backlog line.

### M28 step 3b: results (2026-12-29)

- The rest of the Web Animations API (ADR 0076 sections 8 to 11): the
  constructors, `reverse()`, `updatePlaybackRate()`, `persist()`,
  `commitStyles()`, `updateTiming()`, `setKeyframes()`, the setters,
  `overallProgress`; the events `finish`, `cancel` and `remove` with
  their handlers; the removal of replaced animations. `finish()` and
  `cancel()` queue their event only if a listener exists at the call, as
  in Chromium 148.
- A late phase of the JS collector frees the animations of removed
  elements that nothing reaches; it costs nothing when no host asks.
- `web-animations.json`: 7 cases, 95 rows; the 28 rows of step 3b match;
  5 departures in all (3 new, in the backlog). Five hostile cases: at most
  2.6 s and 437 MiB.
- Review: no must-fix; 13 temporary reach cases of the late phase were
  right. Fixed: tighter hostile limits, an ADR note, a doc comment, a
  backlog line.

### M28 step 4: results (2026-12-29)

- `aspect-ratio` on controls (ADR 0077 section 1): buttons, check boxes,
  radio buttons, selects and text areas follow the ratio in both axes,
  the other controls take their height from their width; a flex or grid
  container with a ratio grows to its content (a single-line row only to
  the items that do not stretch); a ratio item that stretches in a row
  takes its flex base size from the ratio. Chromium 148 differs from the
  fork in the select, the text area and the grid area; swb follows it.
- A separate fix: the content of a button that is higher than the button
  starts at the top, for every button; osm-zagreb at 700 px moves 1 px,
  the other snapshots stay byte equal.
- `aspect-ratio-controls.json`: 551 cases (670 box rows), 61 departure
  rows (intrinsic sizes of range, color and date fields and list boxes,
  file inputs as buttons, `min-width: auto` growth, ratios of 1e-9,
  baselines of clipped inline controls). Three hostile cases
  (`aspect_ratio.py`): at most 1 s and 229 MiB.
- Review: no must-fix. Fixed: three departure reasons, named structs for
  the height tuples, the review's 9 cases in the probe file.

### M28 step 5: results (2026-12-29)

- Rare records (ADR 0077 section 2): two shared records behind
  `ComputedStyle` for the properties that few elements set; 16 bytes per
  style, no change of the peak RSS of three page fixtures.
- `caret-color`, `scrollbar-color`, `text-align-last`, `quotes` with
  nested levels and `quotes: auto` per language (59 measured tags),
  `paint-order` on text, `background-blend-mode`; parsed without an
  effect: `scrollbar-gutter`, `break-*` with the `page-break-*` names,
  `orphans`, `widows`, `print-color-adjust`, `text-rendering`,
  `font-optical-sizing`, `forced-color-adjust`. `caret-color` and
  `scrollbar-color` interpolate.
- `css-second-set-small.json`: 115 cases, 1,512 answers, 30 departure
  rows. Wikipedia's page fixture changes (straight quotation marks, as in
  Chromium); the scores are equal.
- Five hostile cases (`css_small_properties.py`): at most 2.7 s and
  713 MiB (100,000 nested `q`: each quote's pseudo style is a copy;
  bounded; backlog).
- Review: no must-fix. Fixed: a probe case for the language table,
  paint-only tests, an exhaustive match, a line-clamp probe case.

### M28 step 6: results (2026-12-29)

- `border-image` and `-webkit-border-image` (ADR 0077 section 10): the
  five longhands in the rare records, one display item of nine parts with
  the four repeat modes, images and gradients; copies counted only in the
  visible part (a part with more than 1,024 is stretched). A border image
  is damage after a scroll that moves pixels; the scroll oracle stays
  exact.
- `border-image.json`: 145 cases (131 pixel cases), departures for the
  missing interpolation, wrapped inline boxes (one image per fragment), a
  fractional percentage slice with `round` and a few texts. No page
  fixture changes. Five hostile cases: at most 0.3 s.
- Review: one must-fix (a lost match arm from my rebase onto step 5's fix
  round; the stacked tree did not compile); fixed, with a departure
  reason and references.

### M28 step 7: results (2026-12-29)

- 3D transforms (ADR 0077 section 11): the 3D functions and individual
  properties, `perspective`, `perspective-origin`, `transform-style`,
  `backface-visibility`, interpolation by decomposition; a projective
  matrix in the fragment tree (affine matrices keep their paths), planes
  painted by depth, the part behind the eye cut, perspective layers drawn
  with an inverse mapping.
- `transforms-3d.json`: 38 cases; departures: crossing planes are not
  split, `contain: paint` and `content-visibility` flatten (as the
  specification says; Chromium keeps the 3D context), 5 edge points. No
  page fixture changes; the scroll oracle stays exact with 3D. Five
  hostile cases: at most 0.35 s.
- Pages without 3D: the display list build 0.015 to 0.03 ms slower
  (backlog).
- Review: no must-fix. Fixed: four hit-test and input sites used the
  full projective map (a click on the visible part of a box across the
  eye plane missed it), a point on the eye plane.

### M28 step 8: results (2026-12-29)

- Smooth scrolling (ADR 0077 section 12): `scroll-behavior`, the
  `behavior` of the script calls, `focus()`, fragment links and the
  history; Chromium 148's curve (`sqrt(d) / 60` s, at most 1.5 s,
  `cubic-bezier(0.4, 0, 0, 1)`) and start frame; `scrollend`.
- Measured: Chromium 148 on Linux animates the wheel (a notch of 120 px in
  about 195 ms) and the keys (150 ms). The GUI does the same; tests and
  the automation API scroll at once unless they turn it on. A decision
  for the owner's review.
- `smooth-scrolling.json`: 38 cases (12 window cases); the tolerances of
  the real-time samples are named in the test. No page fixture changes;
  the scroll oracle stays exact with smooth scrolls.
- Review: no must-fix. Fixed: length checks, named tolerances, a test of
  the GUI setting, a HashSet per frame.

### M28 step 9: results (2026-12-29)

- Scroll snap (ADR 0077 section 13): the three `scroll-snap-*`
  properties, the snap areas and the choice as Chromium 148 makes it; a
  layout keeps the container on its element. In a window the animated
  wheel snaps in its direction (the fork: nearest); without animation the
  notches add up and take the nearest position, as headless Chromium.
- Every scroll of scripts, of the automation API, of the history and of
  the zoom goes through one entry and snaps.
- `scroll-snap.json`: 148 cases (66 window cases), 18 departure rows. No
  page fixture changes; the scroll oracle stays exact. Four hostile cases.
- Review: one must-fix (a scroll that skipped the snap kept the old snap
  element; the next layout moved the container back); fixed with tests.

### M28 exit: results (2026-12-29)

- Measured at e3cc702d (`out/m28/exit/`): the 14 page fixtures equal the
  base (the M27 exit); the 17 JavaScript fixtures equal or higher
  (js-youtube-watch geometry 0.9843 to 0.9890; js-senko-rts in its high
  mode, 0.9980; js-super-on-and-off-road within its spread); the hostile
  set: default build 1,022 cases, 976 ok, the known failure
  `nest-div-100000`, 43 skipped, and two cases that failed in the full run
  and pass alone (`dialog-modal-over-100000-nodes`: 619 MiB in the full
  run, 519 to 543 MiB alone, 518 at the base; `pointer-lock-motion`, known
  flaky); media build 42 of 42; WebGL build 10 of 10.
- Maintenance (the commit before the exit test): two read-only reviews,
  cleanups that change no rendering (`just snapshot` byte equal), the fix
  of an edge case of step 9 (a scroll in a document without styles) and of
  the flaky cache test of `swb-net`; the rest in the backlog ("(M28
  maintenance)").
- The exit test `crates/automation/tests/m28_exit.rs` records the
  verdicts of the 10 works items: items 2, 8 and 10 met, the others met
  with listed departures. It pins the 8 probe files of M28 (1,258 cases),
  the departure tables, the 43 hostile cases of the 9 new hostile files,
  the backlog lines and the scores, and guards that the damage oracle of
  the scroll that moves pixels stays exact.
