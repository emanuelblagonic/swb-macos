# M15 step 1: diagnosis of the videojs.org player

The report of the diagnosis of the player, written on 2026-11-30 (base
2a40d32 plus the tools of this step). Step 1a measured the page (sections 1
to 8 and 10); step 1b measured the APIs behind it (section 9). The owner
moved dedicated workers out of M15 after this report (2026-11-30, ground
rules), because the page makes no worker. The step numbers in this report
are those of the first plan (3 workers, 4a to 4c Media Source Extensions,
5 text tracks, 6 fullscreen, 7 the rest of the player, 8 the exit test);
since that decision each is one lower (M15 plan). Chromium 148.0.7778.96 (Playwright 1.60, the
`chromium-headless-shell` build, `--mute-audio`). Every Chromium number comes
from a replay of the fixture `fixtures/js/videojs-player` (local, never
committed; section 1) with the player log `tools/player/player-log.js`
(docs/testing.md, "The videojs.org player"), three runs of each scenario
unless a table says otherwise. The calls and the events of the three runs are
equal in order (`plog.py same`); the times differ by a few ms and the
per-second attribute changes interleave differently with the cue changes.
The raw logs are in the notes of the step. This is a historical report: the
statements about swb (section 5, and 9.9 "swb today") describe the base
commit, and sections 7, 8 and 9.11 are plans and open questions that ADR 0048
answers; the current state is in ADR 0048 and docs/devlog.md.

## Summary

- **The page needs no worker.** hls.js 1.7.4 makes its transmuxer worker
  only if `typeof __HLS_WORKER_BUNDLE__ == "function"`; the bundle of the
  page (`adapter.C5TVSzG8.js`) never defines it, so hls.js transmuxes inline
  on the page thread (`enableWorker: true` is a dead setting). No `Worker`
  was made in any of the 43 Chromium runs, with PostHog's bot filter on or
  off. The plan's "PostHog's compression worker" is Sentry's replay worker (a
  Blob URL in `page.CSrtwQSt.js`, made only when Sentry's replay runs, which
  is not configured) and PostHog's `/config` says `sessionRecording: false`.
  The M12 `Worker` stand-in is enough for the player. The owner then moved
  the dedicated workers to the backlog (2026-11-30); the worker probe files
  of section 9 stay for that work.
- **The stream** (section 1): 36 s, HLS with fragmented MP4: 7 H.264
  renditions (360p to 2160p, 1.5 to 28 Mbit/s, 24 fps), 3 AAC renditions,
  9 segments of 4 s; 11 playlists and 100 segment URIs, 334 MB. The URLs are signed per visit and the
  CDN host changes; `capture --hls-all` records one visit completely. Chromium
  finds every request in the replay (0 misses in 43 runs); swb's replay misses
  two PostHog `POST`s (swb is no bot for PostHog).
- **What hls.js does** (section 3): `new MediaSource`, `video.src = blob:`
  (`createObjectURL` of the source), `duration = 35.95354`, two source
  buffers (`video/mp4;codecs=avc1.640020`, `audio/mp4;codecs=mp4a.40.2`),
  `timestampOffset = -0.0427` on both, init segment and media segments in
  `segments` mode, `endOfStream()`. After `play()` the whole stream is
  appended within 1 s (replay is instant). A rendition switch appends the new
  init segment and then the segments: no `changeType`, no `abort`, no change
  of `timestampOffset`; a manual quality choice also calls `remove()` on the
  future range and on the back buffer, which reopens an ended source.
- **The player** (section 3): Video.js 10 skin on a `<video>`; fullscreen on
  the container `div.media-container`, never on the video; the controls hide
  2.0 s after the last pointer or key event and show within 1 to 8 ms of one;
  a click on the video toggles pause 200 ms later (a double click toggles
  fullscreen instead); the spinner shows 0.5 s after `waiting` and hides at
  `playing`; the timeline preview takes the cue of the `kind=metadata` track
  `thumbnails` (36 cues, `storyboard.jpg#xywh=...`); 17 keys and the digits `0` to `9`;
  the settings menu has Quality (Auto and 7 renditions), Speed (0.5 to 2) and
  hidden Audio and Captions.
- **Members of the `ABSENT` list** (section 4): none changes a call or an
  event of the player except the picture-in-picture button (`i`, the button
  and `requestPictureInPicture`, which Chromium runs even headless).
  `getVideoPlaybackQuality`, `mediaCapabilities`, `requestMediaKeySystemAccess`,
  `remote`, `ManagedMediaSource` are read and have fallbacks; `srcObject`,
  `requestVideoFrameCallback`, `captureStream`, `AudioContext`, `MediaStream`
  are never used. `HTMLMediaElement.textTracks` is needed for hls.js to run
  at all (it stops silently without it); `TextTrack`, `VTTCue` and
  `addTextTrack` only for the thumbnails (section 4).
- **swb today** (section 5): hls.js does not run (no `MediaSource`); the
  player falls back to `video.src = <the m3u8>`, swb's loader fails it with
  code 4, and the player shows "Something went wrong." Console: nothing.
- **Budgets** (section 6): the hero at 1280 x 720 (the player picks 720p, 24
  fps) costs Chromium 83 % of one core (renderer 37, GPU process 45) and 670
  MiB in all processes, 480 frames in 20 s with none dropped; the page alone
  costs 2.2 to 2.7 % and 555 MiB, paused 2.7 % and ended 2.4 % (the page's own
  animation, not the video). Navigation to `canplay` 412 ms, `play()` to the
  first frame 31 ms, a seek 260 ms playing and 118 ms paused.
- **Plan** (section 8): MSE can start without workers; the minimal
  `textTracks` belongs to the first hls.js step; native HLS is what Chromium
  148 itself falls back to.

## 1. The fixture

`fixtures/js/videojs-player/` (370 entries, 337 MB, local only). One live visit
of `https://videojs.org/` on 2026-11-30 with `capture --js --steps
tools/player/capture-steps.json --hls-all`: the page loads, the steps hover the
timeline, click play, wait 45 s and hover again; the page itself fetched part of
the stream; `--hls-all` fetched the rest in the same browser context. `fixtures/js/videojs` (M13) is unchanged; its stream URLs expired on
2026-11-27, this fixture's on 2026-12-07 (the replays do not check them).

| Part | Facts |
|---|---|
| Master playlist | `https://stream.mux.com/<id>.m3u8`, HLS version 5, independent segments, no I-frame playlists, no keys |
| Video renditions | 7, all H.264 High, yuv420p, BT.709 limited range, 24 fps (861 frames in 35.92 s), a key frame at the start of each segment, first PTS 0.052 to 0.059 s |
| Audio renditions | 3 (`audio-hi-0`, `-med-0`, `-lo-0`, `#EXT-X-MEDIA` with one `GROUP-ID` per video group), AAC-LC 48 kHz stereo, 1686 frames, 35.968 s |
| Media playlists | VOD, version 7, target duration 4, 9 segments of 4 s (total 35.95354), `EXT-X-MAP` init segment of 620 to 676 bytes, one file per segment (no byte ranges), absolute signed URIs |
| URIs | 111: the master playlist, 10 media playlists (7 video, 3 audio), 10 init segments, 90 media segments |
| Bytes | segments and init: 334 165 057 (video 332.2 MB, audio 1.9 MB); the master has `BANDWIDTH` equal to `AVERAGE-BANDWIDTH` |

| Video rendition | `RESOLUTION` | `BANDWIDTH` | `CODECS` (video) | Bytes (9 segments) | Largest segment |
|---|---|---|---|---|---|
| 360p | 640 x 360 | 1.48 Mbit/s | `avc1.64001f` | 5.0 MB | 0.82 MB |
| 540p | 960 x 540 | 2.84 | `avc1.640020` | 10.0 MB | 1.69 MB |
| 720p | 1280 x 720 | 4.49 | `avc1.640020` | 21.0 MB | 2.73 MB |
| 1080p | 1920 x 1080 | 8.60 | `avc1.64002a` | 40.4 MB | 5.8 MB |
| 1080p | 1920 x 1080 | 11.47 | `avc1.64002a` | 44.5 MB | 5.8 MB |
| 1440p | 2560 x 1440 | 16.81 | `avc1.640033` | 50.6 MB | 7.9 MB |
| 2160p | 3840 x 2160 | 28.02 | `avc1.640034` | 160.7 MB | 19.8 MB |

(The AAC audio of all three groups is 0.45 to 0.88 MB, 100 to 197 kbit/s,
`mp4a.40.2`; the group `audio-hi-0` goes with 720p and up, `-med-0` with 540p,
`-lo-0` with 360p.) The two 1080p renditions share segments 0 to 2 in size.
`ffprobe` ran on the init segment and the nine segments of each rendition
joined in one file.

**Replay.** swb's replay and Chromium's replay answer a request from the
manifest entry of its method, URL (with the query) and request body hash.
Chromium's `Replayer` found every request of every run: 0 missing URLs in the
`load` and in every group of the runs of section 3 (there are none even for
PostHog: its bot filter drops the events, so it sends no `POST`). swb's replay
(`--replay`, JavaScript on, 6 s settle) misses `POST https://videojs.org/ph/i/v0/e/`
and its retry `?retry_count=1` (PostHog sends events in swb; the bodies change
per visit); nothing else. The URLs that the page asks for in a visit are those
of the playlists of the visit, so a replay is exact for the visit of the
capture only. The per-visit query strings (`signature`, `expires`) are inside
the playlists, not computed by the page. swb's replay reads bodies up to
8 MiB into memory at the start and keeps larger ones in their files: this
fixture has 9 bodies above 8 MiB (the 2160p segments, 161 MB) and 177 MB in
smaller ones.

swb's replay of the visit (`swb --headless --js --replay
fixtures/js/videojs-player --now ... --settle-ms 6000`, release build without
the `media` feature) takes 6.4 s (6 s of them the settle) and requests: the
page and its scripts, the poster, the master playlist **twice** and the 540p
rendition playlist once (the media element's loader, which probes the `src`),
the PostHog config; nothing of the storyboard (`<track>` elements do not load),
no init or media segment. Chromium's list: the poster, the storyboard `.vtt`
(initiator `track`) and `.jpg`, the master playlist once, 4 rendition
playlists, and 7 `.m4s` at idle (23 over a whole visit), all by
`XMLHttpRequest`.

## 2. Slow replay

`replay --slow RULE` (Chromium side; `routing.SlowRule`): the answers to the
requests that match a regular expression are late by a fixed time, by `size /
rate`, or never; the first N matching requests can go at once and only the
next K can be late (docs/testing.md). An answer is one piece, so hls.js
measures the whole delay as one load. Measured with it:

| Rule | What the player did (3 runs equal, unless noted) |
|---|---|
| none | 540p for segment 0, then 720p (section 3) |
| `count=2,delay=6000,match=/1\.m4s` (segment 1 of video and audio, 6 s late) | the playhead stops at 3.90 s (`waiting`, `readyState` 2); the spinner shows 0.50 s after `waiting`; the data comes at 15.1 s, the spinner hides and `playing` fires in the same ms. hls.js then chose 720p (seg 1), 360p (seg 2), 540p (seg 3), 720p from seg 4 on: its own choice from the estimated bandwidth; the video size follows (`resize` at playhead 3.99, 7.96, 11.96 and 15.96 s) |
| `rate=600000,match=\.m4s` (4.8 Mbit/s, 1 run) | the levels move between 360p, 540p and 720p; 6 `waiting` events in 50 s, each with a spinner of 0.3 to 5 s (it shows 0.5 s after `waiting`) |
| `rate=250000,match=\.m4s` (2 Mbit/s, 1 run) | 540p for segments 0 and 1, then 360p; a stall at nearly every segment (a `waiting` every 4 s) |
| `after=4,delay=7000,match=\.m4s` | hls.js cancels and asks again for an init segment every 100 ms for 50 s and never recovers: a delay that is longer than hls.js's estimate of the buffer makes it abort each load. It is the player, not the tool |

For swb's replay (`crates/net`, a later feature): `ReplayFetcher` is a
`Fetcher` with `fetch` (whole body) and `fetch_stream`. A slow mode needs a
wrapper `Fetcher` with the same rules (`after`, `count`, `delay`, `rate`,
`stall`; the match is a regex on the URL): `fetch` sleeps before it answers (the
page thread must not sleep: the loader runs on the net thread, and the delay
must count in the page's virtual time in tests); `fetch_stream` returns the
reader after the delay (and paces it by `rate` when a stream should arrive in
pieces, which Chromium's `Fetch.fulfillRequest` cannot do, so the two replays
would differ here). A command line option `--replay-slow RULE` (repeatable) is
the same text as `--slow`. The media byte source (M14) asks with `Range`;
hls.js does not.

## 3. What the player does in Chromium

Times are in ms since the navigation (`performance.now()` of the page; run 1;
the other runs differ by a few ms). "seg" is a media segment of 4 s.

### 3.1 Load and idle for 10 s

| ms | Call or event |
|---|---|
| 12 | the poster `thumbnail.webp?time=4.8&width=2400` (a `link` preload; the player hides it at `play`) |
| 47 | the `<video>` and its text track (`kind=metadata`, `label=thumbnails`, `mode` `disabled`, set to `hidden` at 54) are there; the page makes three `<track>` elements in all (the server-rendered one and two from hydration), one `TextTrack` |
| 54 to 68 | `storyboard.vtt` (initiator `track`); the `load` event of the element at 68: `readyState` 2, 36 cues, `mode` `hidden` |
| 233 | PostHog `/ph/array/<key>/config` (`sessionRecording: false`) |
| 340 | `new VTTCue(0, 0, "")` and `new VTTCue(0, Infinity, "")` (hls.js's feature test) |
| 32 calls up to 399 | `MediaSource.isTypeSupported` for `video/mp4;codecs=avc1.42E01E,mp4a.40.2` (`Hls.isSupported()`), then for the codecs of each level and of the audio groups (`audio/mp4;codecs=mp4a.40.2`, `audio/mpeg`, `audio/mp4; codecs="mp3"` false, `"ac-3"` false) |
| 358 | the master playlist; the playlists, init segments and first segments follow (5 `.m3u8` and 7 `.m4s` requests in the first 0.6 s, all `XMLHttpRequest`, no `Range`) |
| 399 | `new MediaSource()`, `URL.createObjectURL(mediaSource)`, `video.src = "blob:https://videojs.org/..."` |
| 409 | `document.createElement("video")` (a probe element of the skin's media store; never attached): `volume = 0.5` on it, a `volumechange` event; reads of `fullscreenEnabled`, `webkitFullscreenElement`, `pictureInPictureEnabled`, `pictureInPictureElement`, `remote`, `disableRemotePlayback` |
| 419 | `storyboard.jpg` (an `<img crossorigin=anonymous>` of the timeline preview, loaded before any hover) |
| 428 to 430 | `loadstart`; `sourceopen`; 447 `mediaSource.duration = 35.95354`; 450 `durationchange` |
| 493 | `addSourceBuffer("video/mp4;codecs=avc1.640020")` and `addSourceBuffer("audio/mp4;codecs=mp4a.40.2")`; `addsourcebuffer` events (the source's `sourceBuffers` list: 2) |
| 494 to 496 | `appendBuffer`: video init segment (676 bytes), audio init (620); `timestampOffset = -0.0426667` on each; video segment 0 (540p, 812 890), audio segment 0 (`audio-med-0`, 67 129); every append: `updatestart`, `update`, `updateend` |
| 497 to 505 | `durationchange` (buffered 0 to 0.709), `resize` (960 x 540), `loadedmetadata` |
| 529 | the audio group changes to `audio-hi-0`: init (620) and segment 0 (99 077) are appended again over the same range |
| 538 | `loadeddata`, `canplay`, `canplaythrough` (`readyState` 4; buffered 0 to 3.962 video, 0 to 3.968 audio); 771 `progress` |
| 2300 | the controls hide (`data-user-active` removed from the controls; no input since the load) |
| every 5 s | `getVideoPlaybackQuality()` (hls.js's frame rate monitor) |

Nothing else is requested for the rest of the 10 s: the player loads the first
segment of each track (a `preload` of metadata) and waits for play. The
default `MediaSource` appends use `mode` `segments`, the append window 0 to
infinity. The three runs are equal.

### 3.2 Play to the end

Click on the play button at 3040 ms (run 1). The skin sets `data-started`,
the poster goes, the button's label is "Pause"; `play()` is called 1 ms after
the `click` event and resolves in 9 ms; `play` and `playing` fire at once
(buffered data is there).

| ms after `play()` | Call or event |
|---|---|
| +76 | the init segment of 720p (675 bytes) is appended to the video buffer, then segment 1 of 720p (1 565 212): the first switch, 540p to 720p (`capLevelToPlayerSize`: the player is 1180 x 570); the audio segment 1 (`audio-hi-0`, 97 934) |
| +210 to +930 | segments 2 to 8: audio (97 to 99 KB) and video (1.9 to 2.7 MB, 720p) in pairs, a pair every 0.1 to 0.15 s (`bufBefore` 0-7.96 to 0-31.99); the replay answers at once |
| +950 | `endOfStream()` after the last append; `sourceended`; `duration` becomes the buffered end, 35.925333 (`durationchange`) |
| +4030 | `resize` 1280 x 720 when the playhead reaches segment 1 (3.96 s) |
| every 250 ms | `timeupdate` (the log keeps one a second); the aria label of the remaining time changes once a second |
| +36 020 | `pause` and `ended` at 35.925 s; the button becomes "Replay" (`data-ended`); the controls come back |

`timestampOffset` stays -0.0426667; there is no `abort`, `remove` or
`changeType`. The stream played 36.0 s of wall time; the visit made 23 `.m4s`
and 5 `.m3u8` requests.

### 3.3 Seek (click and drag on the timeline), pause and play

The timeline is `div.media-time-slider`, a slider that sets
`currentTime` on `pointerup` (a click) and at every `pointermove` while
the pointer is down (a drag). Times from three runs.

| Action | Calls and events | Time |
|---|---|---|
| click at 50 % while playing | `pointerdown`, `pointerup`; `video.currentTime = 17.90` on `pointerup`; `seeking`, `waiting` (rs 1), then `seeked`, `canplay`, `playing`, `canplaythrough` at once; no request, no `appendBuffer` (the data is in the buffer) | 162 to 188 ms from the set to `seeked` |
| drag from 20 % to 70 % while playing | `currentTime = 16.17` and `25.13` at the two `pointermove`s, each with `seeking`, `waiting`, `seeked`, `canplay`, `playing` | 43 to 45 ms and 108 to 119 ms |
| click on the play button while it is shown | `play()` (or `pause()`) 0.5 to 1 ms after the `click` event | 1 ms |
| click on the video | `pause()` 200 ms after the click (a tap that waits for a double tap); a double click calls `requestFullscreen` instead (3.5) | 200 ms |
| click at 10 % while paused | `currentTime = 3.60`, `seeking`, `resize` (960 x 540: the buffer holds 540p at this position), `seeked`, `canplay`, `canplaythrough`; no `playing` | 142 to 162 ms |
| play again | `play()`, `play`, `playing`; `resize` to 1280 x 720 at 3.94 s | |

A click at the place of the play button after the controls hid (2 s without
input) has the video as its target (`pointerdown` on `video`): a tap, 200 ms
late. The three runs are equal in their calls and events.

### 3.4 The timeline preview (hover)

Pointer moves over the timeline at 25, 50, 95 and 0 % (900 ms each; one `hover` step
each; the scenario's first row is the move into the player):

| What | Values |
|---|---|
| shows | `div.media-slider-preview` gets `data-pointing` and `data-interactive` on the move; the popup `div.media-slider-thumbnail` goes from opacity 0 (152 x 85) to 1 (190 x 106) with the pointer's x at its center; the label `output.media-time-slider-value` shows the time (0:08 at 25 %, 0:17 at 50 %, 0:34 at 95 %, 0:00 at 0 %) |
| the image | `img.media-slider-thumbnail-image` (`storyboard.jpg`, natural 1420 x 1280, shown at 960 x 866) with `transform: translate(-x px, -y px)` that puts the tile of the cue under the popup: (-577, -110) at 0:08, (-577, -326) at 0:17, (-769, -651) at 0:34, (-1, -1) at 0:00 |
| the track | the `<track kind=metadata label=thumbnails default>`; the player sets `mode = "hidden"`; 36 cues, each 0.996 s long, text `https://image.mux.com/<id>/storyboard.jpg#xywh=x,y,284,160` (5 columns, 8 rows); the player reads `track.cues` and `cue.text` (108 reads at load, 177 over a long run), `cue.startTime`, `endTime`, `activeCues` (one cue at a time during play: `cuechange` fires, 1 a second) |
| requests | none on hover: `storyboard.vtt` (initiator `track`, 54 ms) and `storyboard.jpg` (419 ms) are loaded at the start |
| leaves | the popup fades out (opacity 0) when the pointer leaves the timeline |

### 3.5 Fullscreen

The button (`.media-fullscreen-button`), the key `f` (focus in the player), a
double click on the video (center region) and the API. Headless Chromium 148,
viewport 1280 x 800, `screen` 1280 x 800.

| Action | `requestFullscreen` on | Events | Sizes |
|---|---|---|---|
| button | `div.media-skin.media-container` (4 ms after the click), no options | promise resolved at +16 ms; `fullscreenchange` at +34 ms (target the container) | `innerWidth` 1280, `innerHeight` 800 (unchanged), `outerWidth` 800, `outerHeight` 600 (headless quirk), the container's rect 0, 0, 1280 x 800 |
| `Escape` (a key event of the page) | | **no exit**: the page gets `keydown` and `keyup` only; the browser's own Escape handling is not in the input path of the tool | still fullscreen |
| `f` while fullscreen | `exitFullscreen()` | resolved at +20 ms, `fullscreenchange` at +35 ms with `fullscreenElement` null | back to 1280 x 800 outer |
| `f` again | `requestFullscreen()` on the container | as the button | |
| `container.requestFullscreen()` while fullscreen | | resolves at once, no event | |
| double click on the video | on the container, 2 ms after the first click (the second click and the `dblclick` come after it) | `fullscreenchange` | as the button |
| `documentElement.requestFullscreen()` while the container is fullscreen | | `fullscreenElement` becomes `html` (rect 0, 0, 1280 x 3300) | |
| `exitFullscreen()` | | back to the container, not out (a stack of fullscreen elements) | |

The player calls `webkitRequestFullscreen` only if `requestFullscreen` is not a
function and `webkitSetPresentationMode` after that; `webkitEnterFullscreen` is
not in the scripts. It reads `document.fullscreenElement` and
`webkitFullscreenElement` (37 reads of the first in a run), `fullscreenEnabled`
(4 reads). Entering fullscreen while
picture-in-picture is on calls `exitPictureInPicture()` first.

### 3.6 Keyboard shortcuts

From `hotkeys` and `playback-hotkeys` (the target's scripts) and measured with
one key each (focus on `div.media-container`; the hotkeys listen on the
container, not the document: `k` with the focus on the body did nothing):

| Key | Effect (measured) |
|---|---|
| `Space`, `k` | toggle pause |
| `m` | toggle `muted` (`volumechange`) |
| `ArrowRight`, `l` | `currentTime` + 10 s (the seek buttons say 10) |
| `ArrowLeft`, `j` | `currentTime` - 10 s |
| `ArrowUp`, `ArrowDown` | `volume` + 0.05, - 0.05 (1.00 to 0.95 to 0.90 to 0.95) |
| `0` to `9` | `currentTime` = digit x 10 % of the duration (`5`: 17.96 s, `9`: 32.3 s, `0`: 0) |
| `Home`, `End` | seek to 0 and to 100 % (`End`: `ended`, paused) |
| `>`, `<` | `playbackRate` + one step of the speed list (1 to 1.25) and back (`ratechange`) |
| `f` | toggle fullscreen (3.5) |
| `c` | toggle subtitles (no effect here: no caption track) |
| `i` | picture-in-picture: `requestPictureInPicture()` runs in headless Chromium (`enterpictureinpicture`); `f` or the button then leaves it first |
| `Space`, `Enter` on the focused play button | the button's own activation (a native button) |

Gestures: a click on the video toggles pause after 200 ms (measured); a double
click in the center toggles fullscreen (measured); on the left and the right
region it seeks by one step and a touch tap toggles the controls (from the
script `hotkeys`, not measured). The attribute `aria-keyshortcuts` of the
buttons lists their keys.

### 3.7 Auto-hide of the controls

`data-user-active` on the controls and on their groups is removed 2.0 s after
the last pointer move, press or key, and set again within 1 to 8 ms of the next
one; the skin's `data-controls-visible` is `data-user-active` or paused or
ended. Three runs, all equal:

| Case | Hide after | Show |
|---|---|---|
| after the load, no input | 2300 ms after the navigation (the skin starts at 300 ms) | |
| playing, pointer rests inside the player | 2003 to 2028 ms | `pointermove`: 1 to 4 ms |
| playing, a key (`ArrowLeft`) | 2008 ms after the key | `focus()` and the key itself |
| a click on the play button, playing | 2012 ms after the click | |
| paused (click on the video) | `data-user-active` goes after 2.0 s but the skin stays visible (`data-controls-visible`) | |
| pointer on the controls (over the timeline) | 2002 ms after its last move: the controls hide under a resting pointer | a move |
| pointer leaves the player and comes back | (already hidden) | the move back: 2 ms |
| `k` | | 3 ms |

### 3.8 The spinner

`div.media-buffering-indicator` (and `div.video-controls-center-buffering`)
get `data-visible` 0.50 s after the `waiting` event and lose it in the same ms
as `playing`. With the slow replay of section 2 (`count=2,delay=6000,
match=/1\.m4s`; three runs): `waiting` at ct 3.90 s (`readyState` 2), the
spinner at +498 ms, the data 6.1 s after its request, `playing` and the
spinner off in the same ms. A seek that is served from the buffer fires
`waiting` and then `seeked` and `playing` within 45 to 190 ms: no spinner (none
in the three runs of the seek scenario).

### 3.9 Rendition switches and the quality menu

**hls.js's own choice.** Unthrottled replay: 540p for segment 0 (the first
level of the master), 720p from segment 1 (the init segment of 720p is
appended before it; nothing else). With the slow replay of section 2
(`count=2,delay=6000,match=/1\.m4s`; three runs, equal):

| Time (ms) | Append to the video buffer | Appended before it |
|---|---|---|
| 484 | 540p segment 0 (812 890) | init 540p (676) |
| 15 122 (after the stall) | 720p segment 1 (1 565 212) | init 720p (675) |
| 15 170 | 360p segment 1 and 2 (292 943, 634 678), over the range 4 to 12 s | init 676 (360p; the same size as 540p's) |
| 15 258 | 540p segment 3 | init 676 |
| 15 401 | 720p segments 4 to 8 | init 675 |

The `resize` events show what the element played: 1280 x 720 at 3.99 s (segment
1 is 720p although the 360p segment 1 was appended after it, over the same
range: the later append did not replace the frames that were already there, or
the element kept them), 640 x 360 at 7.96 s (segment 2), 960 x 540 at 11.96 s,
1280 x 720 at 15.96 s. Which frames of an overlapping append Chromium keeps is
open for the probes of step 1b. The audio buffer gets the init segment of its
group (620 bytes) before the segments when the group changes (`audio-lo-0`
with 360p, `-med-0` with 540p, `-hi-0` with 720p and up) and sometimes again
for the same group. Each switch is the new init segment and then the segments of
the new level: no `changeType` (the codecs are `avc1.6400xx`; hls.js asks
`isTypeSupported` for each), no `abort`, no `remove`, the same
`timestampOffset`, the source stays `open` until `endOfStream()`.

**The quality menu** (Settings, Quality): Auto (the hint shows "Auto (540p)"
and later "Auto (720p)"), 360p, 540p, 720p, 1080p HD 8.6 Mbps, 1080p HD 11.5
Mbps, 1440p HD, 2160p 4K. The menu stays open after a choice until `Escape`.
Four choices in a row (three runs, equal in calls and events; the playhead was
at 7.2, 15.6, 24.0 and 32.1 s at the clicks):

| Choice | Calls (ms after the click on the item) |
|---|---|
| 1080p 8.6 Mbit/s | 2: `remove(12.97, 35.93)` on the video buffer (from 5.8 s ahead of the playhead to the end), 43: `remove(0, 2.96)` (the back buffer), 43: `ms.duration = 35.95354` (the source was `ended`: the removal reopened it), 393: init 675, 414: 1080p segment 3 (5.1 MB) and segments 4 to 8 up to 1.8 s later, `endOfStream()` at 1.84 s; the buffer holds 720p from 4 to 12.9 s and 1080p after it; `resize` 1920 x 1080 at 11.96 s |
| 360p | `remove(20.98, end)` on **both** buffers, `remove(0, 10.97)` on both, `duration`, audio `-lo-0` init and segment 0 (51 283; the audio restarts from segment 0: the buffer then has 0 to 3.97 and 10.99 to 21), video init 676 and 360p segments 5 to 8 (all within 0.15 s), `endOfStream()` 0.57 s later; `resize` 640 x 360 at 19.97 s |
| 2160p | `remove(28.99, end)`, `remove(0, 22.98)` on the video buffer; the audio group `-hi-0`: init and segment 8; init 675 and 2160p segments 7 (19.8 MB) and 8 (16.5 MB) 3.9 s and 6.1 s after the click (the replay carries 36 MB through the DevTools protocol); `endOfStream()` at 6.2 s; `resize` 3840 x 2160 at 32.0 s; `ended` at 35.925 s |
| Auto | the click came 0.3 s before the end: nothing is appended or removed; the hint reads "Auto (2160p)" |

No `waiting`, no spinner and no stall in the three runs: the playhead is
always inside the data. A manual choice flushes only the range ahead of the
next segment, so the switch needs no seek.

One earlier run of the same menu, with the last choice (Auto) 0.4 s before the
end, stalled: the audio group changed back to `-hi-0`, its segment 8 was
appended to the ended source (reopening it: `sourceopen`), `duration` was set
again to 35.95354 while the buffered end was 35.903, `endOfStream()` was not
called again, and the element waited at 35.854 s with `readyState` 2 and the
spinner on for the 20 s of the run. It is hls.js's tail behavior with
Chromium's rule that an append or a `remove` on an `ended` source reopens it
(MSE spec, `appendBuffer` and `remove`): swb's source must reopen in the same
cases, with the same events in the same order, or the end of the stream
differs.

### 3.10 Mute, volume, settings

| Action | Result |
|---|---|
| click the mute button | `muted` true, `volumechange`; a vertical volume slider (`.media-volume-slider`, 32 x 72 at 105, 566) is there above the button after the click (the button has `aria-haspopup="dialog"`); after the second click it is not |
| click again | `muted` false |
| `ArrowUp` / `ArrowDown` | `volume` 0.05 steps (3.6) |
| the Settings button | a popover (`popover="manual"`) with Quality (hint "Auto (540p)"), Audio (hidden: one track), Speed ("1x") and Captions (hidden: no track); `aria-expanded`; `Escape` closes a submenu and then the menu |
| Speed submenu | 0.5x, 0.75x, 1x (checked), 1.25x, 1.5x, 1.75x, 2x (`menuitemradio`, `aria-checked`) |

### 3.11 Workers

hls.js makes no worker (the first summary point). The only `Worker` code in
the page's scripts is Sentry's replay compression worker, a Blob URL made by
`new Worker(URL.createObjectURL(new Blob([...])))` in `page.CSrtwQSt.js`
(`Kg`, `qg`) when the replay integration starts (the scripts have the check of `replaysSessionSampleRate`, no value for it), and hls.js's `ro()` (a Blob URL
of `__HLS_WORKER_BUNDLE__`, which is not defined). Over the 43 runs of the
diagnosis, with the bot filter of PostHog on (the default for a headless
Chromium) and with `navigator.webdriver` false and another user agent (PostHog
still dropped its events), the log has no `Worker` construction, no
`postMessage` and no `Blob` URL besides the media source's. PostHog's config for
the visit is `"sessionRecording": false`, so its recorder (the other worker
that the plan named) does not start either.

## 4. Members of the `ABSENT` list and the other APIs

The log wraps the members of the `ABSENT` list of
`crates/engine/tests/media_exit.rs` that Chromium has in an accessor that logs
each read with the calling script and returns the real value (`in` and `typeof`
stay as they are; an `in` test itself cannot be seen); the names that Chromium
lacks were looked for in the 243 scripts of the fixture (the target's own
code) and with a run that adds accessors for them (`traceAbsent`; the page
behaves the same). Then a run with the members **deleted** (`delete`:
`getVideoPlaybackQuality`, `requestPictureInPicture`, `disablePictureInPicture`,
`onenterpictureinpicture`, `onleavepictureinpicture`, `AudioContext`,
`MediaStream`, `captureStream`, `srcObject`, `requestVideoFrameCallback`,
`cancelVideoFrameCallback`, `MediaKeys`, `mediaKeys`, `setMediaKeys`,
`onencrypted`, `onwaitingforkey`, `requestMediaKeySystemAccess`,
`RemotePlayback`, `remote`, `disableRemotePlayback`, `MediaCapabilities`,
`mediaCapabilities`, `MediaSession`, `mediaSession`, `mediaDevices`, `sinkId`,
`setSinkId`, `preservesPitch`, `controlsList`, `VideoPlaybackQuality`): the
calls and events of the `short` scenario (load, 3 s idle, play 8 s) are the same as with
them: the logs differ in the deletion records, the reads of the members and the
order of the events of the two source buffers (which also differs between runs). So **none of these members
changes what the player does**, except two groups:

| Member (holder) | Read by (script, when) | Reads in a visit | Effect of its absence |
|---|---|---|---|
| `HTMLMediaElement.textTracks` (not on the list: swb lacks it too) | hls.js (the subtitle track controller tests `textTracks && 'onchange' in textTracks` and lists the tracks), the skin | 17 mentions in `adapter`; 29 reads at load, 37 in a longer run | **hls.js stops silently** after `sourceopen` and `duration`: no `addSourceBuffer`, no segment, no error, no console message (`readyState` 0, the player keeps showing "playing"). With the other text track members (`TextTrack`, `TextTrackList`, `TextTrackCue`, `VTTCue`, `addTextTrack`) deleted and `textTracks` kept, the stream plays as before (23 appends) |
| `requestPictureInPicture`, `exitPictureInPicture`, `pictureInPictureEnabled`, `pictureInPictureElement`, `disablePictureInPicture` | the skin at attach (availability), the `i` key and the button | 1 to 10 reads each | **the picture-in-picture button is not rendered** (the buttons are the same without `.media-pip-button`; measured with `requestPictureInPicture` deleted and `pictureInPictureEnabled` false); the `i` key does nothing. The one expected departure of works item 1 |
| `ManagedMediaSource` (absent in Chromium) | hls.js `Oe()`, `ke()`, `supports` | 13 | none: `undefined` makes hls.js take `MediaSource` |
| `getVideoPlaybackQuality` | hls.js frame monitor at 288 ms and every 5 s | 11 in a 51 s run | none: falls back to `webkitDecodedFrameCount` and `webkitDroppedFrameCount` (reads of two numbers; `undefined` is no sample) |
| `mediaCapabilities` (navigator), `MediaCapabilities` | hls.js `findBestLevel` at 311 ms (`typeof decodingInfo`); the window name by a script at 27 ms | 2 and 2 | none: `decodingInfo` was never called |
| `requestMediaKeySystemAccess` (navigator) | hls.js EME helper at load | 2 | none (`emeEnabled` is off) |
| `remote`, `disableRemotePlayback` | the skin at attach (the cast support), `cast.GdVR4jJr.js` | 50 and 1 | none visible: no cast button |
| `webkitFullscreenElement` (read), `webkitRequestFullscreen` and `webkitSetPresentationMode` (never read) | the fullscreen helper of the skin | 6 | the last two run only if `requestFullscreen` is not a function |
| `srcObject`, `requestVideoFrameCallback`, `cancelVideoFrameCallback`, `captureStream`, `AudioContext`, `webkitAudioContext`, `MediaStream`, `RemotePlayback`, `mediaSession`, `mediaDevices`, `sinkId`, `setSinkId`, `preservesPitch`, `controlsList`, `loading`, `VideoPlaybackQuality`, `onenterpictureinpicture`, `onleavepictureinpicture`, `webkitEnterFullscreen`, `webkitDisplayingFullscreen` | no script of the page mentions them; no read in any run | 0 | none |
| `SharedArrayBuffer` | hls.js (`typeof`, `instanceof` in `Me()`) | 2 | none |
| `WebAssembly` | Sentry only (an exception test) | | none |

The other members that the player needs and that swb lacks (`MediaSource`,
`SourceBuffer`, `SourceBufferList`, `URL.createObjectURL(MediaSource)`,
`requestFullscreen`, `exitFullscreen`, `fullscreenElement`, `fullscreenEnabled`,
`fullscreenchange`, `TextTrack`, `TextTrackList`, `VTTCue`, `HTMLTrackElement.track`
and its `load`) are in section 7. A run without codecs (`MediaSource.isTypeSupported`
false and `canPlayType` `""` for everything) shows Chromium's own fallback:
hls.js is not used, the skin sets `video.src = <the m3u8 URL>` and **Chromium
148 plays it natively** (its media pipeline has HLS), so "a Chromium without
these codecs" cannot be measured by hiding the codec tests. swb's fallback is
the same `src`, which swb's loader cannot play (section 5).

## 5. swb at the base commit

Release build of 2a40d32, `--headless --js --replay fixtures/js/videojs-player
--now ... --settle-ms 6000`, with and without the `media` feature (the same
result; `canPlayType('video/mp4; codecs="avc1.640020"')` is `"probably"` with
it and `""` without).

- **Console and errors**: nothing (`RUST_LOG=console=debug`): no script error,
  no warning. hls.js is never started: `Hls.isSupported()` is false because
  `MediaSource` is undefined, and the skin's fallback sets `video.src` to the
  master playlist (`https://stream.mux.com/<id>.m3u8`).
- **The element**: `networkState` 3, `readyState` 0, `error.code` 4
  (`MEDIA_ERR_SRC_NOT_SUPPORTED`); `canPlayType('application/vnd.apple.mpegurl')`
  is `""`. A click on play changes nothing (`paused` stays true, the label stays
  "Play").
- **The player's error dialog**: the skin shows "Something went wrong. This
  media could not be loaded. It may be unavailable, or your browser may not
  support its format." with an OK button over the blurred poster (screenshot of
  the run: the dialog in the middle of the hero, the title text through it).
- **The controls**: the rest of the skin is there (seek buttons, play, mute,
  time, settings) but **no fullscreen and no picture-in-picture button**
  (Chromium has both; the skin renders them only when the APIs say they are
  available: `document.fullscreenEnabled` is undefined).
- **APIs reached before it stops** (swb has no player log; from the state
  and the path of the scripts): `document.createElement('video')`,
  `canPlayType`, `video.src`, the element's error state. Not reached: `MediaSource`, `URL.createObjectURL` of a source, any
  `SourceBuffer` call, `Worker` (a stand-in exists and nothing makes one),
  text tracks (`video.textTracks`, `TextTrack`, `VTTCue` and `track.track` are
  undefined: the `<track>` loads nothing; `storyboard.vtt` and `.jpg` are not
  requested), the Fullscreen API, `getVideoPlaybackQuality`,
  `requestVideoFrameCallback`.
- **Requests**: see section 1: the master playlist twice and the 540p playlist
  once (the loader's probe of `src`), and the two PostHog `POST`s that the
  fixture lacks.

## 6. Budgets

`tools/player/player_budget.py` (the method of `swbtools media-cpu`: CDP
`SystemInfo.getProcessInfo` CPU time by process type over 20 s, `VmRSS` of the
processes, `getVideoPlaybackQuality()`), the hero at a window of 1280 x 720,
headless shell (software compositing and raster: the "GPU" process is
SwiftShader), muted, JavaScript on, the fixture replayed (the stream comes at
once), idle machine, one Chromium at a time, three runs (the numbers of the
three agree within 7 %). The player picks 540p for the first 4 s and 720p after
that; the video is 1280 x 720 when it plays.

| Phase (20 s each) | CPU, % of one core | renderer / GPU | Memory (RSS of all processes) | Frames / dropped |
|---|---|---|---|---|
| the page before play | 2.2 to 2.7 | 1.5 / 0.8 | 554 to 557 MiB | |
| playing (3 s after the click) | **82.8 to 88.3** (median 83.1) | 37.0 / 45.4 | 668 to 675 MiB | 479 to 480 / 0 |
| paused | 2.5 to 2.8 | 1.9 / 0.4 | 613 to 614 MiB | |
| ended | 1.9 to 2.4 | 1.4 / 0.5 | 618 MiB | |

The page costs 2 to 3 % of a core with no video playing (its own CSS
animations and timers, the marquee and the hero reveal): a paused or ended
hero is not 0.0 % as in M14's measurement of a bare video, it is the page's
number. The video adds 0.0 to 0.1 % when paused and when ended. Memory above
the page before play: +115 MiB playing (the decoded frames, the media pipeline,
the buffered stream: 21 MB of 720p and 1 MB of audio), +58 MiB paused (the
buffer stays) and +63 MiB ended.

| Time (median, maximum of three) | ms |
|---|---|
| navigation to `loadedmetadata` | 382 (382) |
| navigation to `loadeddata` and `canplay` | 412 (413) |
| click on play to `playing` | 11.8 (14.6) |
| click on play to the first presented frame (`requestVideoFrameCallback`) | 31 (135) |
| a click on the timeline while playing to `seeked` / to the first presented frame | 260 (262) / 364 (365) |
| a click on the timeline while paused to `seeked` | 118 (131) |

A paused video presents no frame in the headless shell (its first
`requestVideoFrameCallback` comes after `play()`), so the first picture of a
visit is the poster (loaded at 20 ms) and the first frame of the video
appears at the first play. The video had 2 `resize` events in the run (540p to
720p, and 720p to 540p at the seek to 30 %, which is in the first segment).

**Proposed budgets for swb** (works item 10; GUI, release build, JavaScript
on, replay of the fixture; the development machine; window 1280 x 720; the
method of M14: a ceiling relative to Chromium that step 8 lowers to what swb
reaches, plus limits that do not depend on the speed):

- The hero plays 20 s with **no dropped frame** (480 frames at 24 fps), the
  video is 1280 x 720 after segment 0 (the choice of hls.js; the same
  renditions as Chromium on the replay of the same fixture), CPU at most **200 %
  of one core** in all threads (Chromium needs 83 %; swb decodes 720p H.264
  with FFmpeg on the CPU, renders on the CPU, runs hls.js in `swb-js`, and
  appends in the main thread; the ceiling is 2.4 times Chromium's number,
  where M14's 1080p ceiling was 6 times: 720p at 24 fps is 0.4 of the pixels
  rate of 1080p at 30 fps), resident memory at most **600 MiB above the idle
  page** (the track buffers of 36 s of 720p are 22 MB; the limit is the M14
  frame budget plus the buffers).
- The track buffers have a quota (a limit of coded bytes per source buffer)
  and `appendBuffer` throws `QuotaExceededError` above it, as Chromium does;
  hls.js's own limit is 60 MB (`maxBufferSize`) and it frees the back buffer
  on that error. The choice of 2160p (160 MB for the stream) must not grow
  swb above the quota (the ADR sets the number; 150 MiB per buffer is the
  figure to measure in Chromium, step 1b).
- Paused and ended: the CPU of the page **plus at most 1 point** of one core
  (Chromium: the page 2.2 to 2.7 %, paused 2.5 to 2.8 %, ended 1.9 to 2.4 %;
  the media part is 0.0 to 0.1), no frame timer, no audio callback, no
  decoder thread running; the same as the rule of M14, measured against the
  page's own idle number in the same run.
- Start: `canplay` at most **1.5 s** after the navigation on the replay
  (Chromium 0.41 s; hls.js starts about 0.3 s after the navigation; the
  figure depends on the speed of `swb-js` on the 600 KB `adapter` script that
  holds hls.js, measured in step 4c); the first presented frame at most **300 ms** after the click on play
  (Chromium 31 ms, at most 135).
- A seek by a click on the timeline shows the new frame within **500 ms**
  playing and **250 ms** paused (Chromium 260 and 118 ms).
- All appends of a visit (8 video and 8 audio segments of 720p, 22 MB) done
  within **3 s** of the click on play (Chromium 0.95 s, with the network at
  once).
- Hostile streams and appends (works item 10): the limits of M14 feature
  10a for the byte source and the frame size, a quota for the track buffers,
  and at most one `appendBuffer` in flight per buffer.

## 7. What the page needs of the later steps

The works items of M15 and what the page does for each (the measured log of
section 3 is the source). "Missing" is what swb lacks today (M14 base).

| Item | What the page calls or needs | Missing in swb |
|---|---|---|
| 1 First view | hls.js: `XMLHttpRequest` for the playlists and segments (cross-origin `GET`, no `Range`, `arraybuffer` bodies of up to 20 MB, `abort()`); `MediaSource` (constructor, `isTypeSupported` with 10 different strings (the codecs of the levels, `audio/mpeg`, and false answers for `mp3` and `ac-3` in `audio/mp4`), `sourceopen`, `duration` setter, `addSourceBuffer` twice, `endOfStream`, `sourceBuffers` and its events); `SourceBuffer` (`appendBuffer` of a `Uint8Array`, `updating`, `buffered`, `timestampOffset` **negative** (-0.0427), `mode`, `appendWindowStart` and `End`, `updatestart`/`update`/`updateend`); `URL.createObjectURL(mediaSource)` and `video.src = blob:`; the element's events in order (`loadstart`, `durationchange`, `resize`, `loadedmetadata`, `loadeddata`, `canplay`, `canplaythrough`, `progress`) with `videoWidth` 960 x 540 from the first segment; **`HTMLMediaElement.textTracks`** (without it hls.js stops silently); `<track kind=metadata default>` loading `storyboard.vtt` (CORS: `crossorigin=anonymous`); an `<img crossorigin=anonymous>` of the storyboard; a probe `<video>` with `volume = 0.5`; a poster | the media source and its buffers, `textTracks`, the track loading; `XMLHttpRequest` exists, its use for 20 MB bodies is not measured |
| 2 Play, pause, seek, mute, volume | `play()` (a promise), `pause()`, `currentTime` set on `pointerup` and per `pointermove` of a drag (a seek inside buffered data: `seeking`, `waiting`, `seeked`, `canplay`, `playing`, 45 to 190 ms in Chromium), `timeupdate` every 250 ms, `muted`, `volume`, `volumechange`, `ended` and `pause` at the end, a replay from the end | the seek inside an MSE buffer |
| 3 Thumbnails | `TextTrack.mode = "hidden"`, `track.cues` (36 `VTTCue`s: `startTime`, `endTime`, `text`), `activeCues` and `cuechange`, the WebVTT parser, `HTMLTrackElement` (`load` event, `readyState`, `track`), `VTTCue` constructor | all |
| 4 Fullscreen | `container.requestFullscreen()` (a promise), `document.exitFullscreen()`, `fullscreenElement`, `fullscreenEnabled`, `fullscreenchange`, a stack of fullscreen elements; the container is the top layer and fills the viewport (headless: the viewport size does not change); `Escape` is not delivered to the page as an exit (the window leaves fullscreen) | all |
| 5 Keys | `keydown` on the container (`key` `" "`, `k`, `m`, `ArrowLeft`, ..., `0` to `9`, `Home`, `End`, `>`, `<`, `f`, `c`, `i`), `focus()` on a `tabindex=0` element; `playbackRate` set to 1.25 and back (`>`, `<`, the Speed menu: a stored value is enough; M15 plays at 1) | none of its own (needs the rest) |
| 6 Auto-hide | `setTimeout` 2000 ms restarted by `pointermove`, `pointerdown`, `keydown` and `focus`; `data-user-active` and `data-controls-visible` selectors | none (M13 timers) |
| 7 Spinner | `waiting` when the buffer runs dry, `playing` when data comes, `readyState` 2 at the stall; a 0.5 s timer | the stall behavior of the MSE playback |
| 8 Rendition switches | the init segment of another level appended in `segments` mode over buffered data, then the segments; `remove(start, end)` of the future range and of the back buffer; the audio group switch (the init segment again); an append or a `remove` on an `ended` source reopens it (`sourceopen`) and `duration` is set again; `resize` at each size change (540p to 720p and so on) | all; and `resize` on a stream size change (backlog of M14 10a) |
| 9 Audio in sync | two buffers (video, audio) appended in pairs; the audio rendition changes with the video level (`-lo-0`, `-med-0`, `-hi-0`: AAC 48 kHz, the same decoder configuration) | the pipeline's input from the track buffers |
| 10 Budgets | section 6; hls.js runs on the page thread (inline transmuxer, `adapter` 600 KB): the cost of its start and of each segment in `swb-js` | measure in step 4c |
| 11 APIs beyond the page | step 1b | |
| 12 No new script error | the console is clean in Chromium (one PostHog warning about bots); in swb it is clean now | keep |

## 8. Open questions for the ADR (step 2) and changes to the plan

**Changes to the plan (steps 2 to 8).**

1. **The hero needs no worker.** Step 3 (dedicated workers) is independent of
   the player: nothing of works items 1 to 10 waits for it. Keep it in M15
   (the owner's decision and works item 11), but order it after the player
   steps, or let the ADR (step 2) decide the Media Source Extensions first, so
   that the first usable hero (the player on the new fixture) is not blocked by
   the larger job. The plan's text about hls.js's transmuxer in a worker and
   PostHog's compression worker is wrong for this page and should be taken out
   of the "What the page does" paragraph.
2. **`HTMLMediaElement.textTracks` moves into step 4** (before 4c): an empty
   `TextTrackList` (with `length`, indexing, `addEventListener` and an
   `onchange` property) is what keeps hls.js running; without it the page shows
   a poster, no error and no spinner. The rest of the text tracks stays in
   step 5 and serves the thumbnails (item 3) only.
3. **hls.js uses `XMLHttpRequest`**, not `fetch`: step 4c checks the
   cross-origin `XMLHttpRequest` with `responseType = "arraybuffer"` and
   `abort()` against the replay (CORS headers as in docs/testing.md, "Request
   interception").
4. **A step-4 limit with an observable behavior: the track buffer quota.**
   hls.js (`maxBufferSize` 60 MB, no back-buffer limit) buffers the whole 36 s
   at once on a fast network: 22 MB at 720p, 40 MB at 1080p, 36 MB for the
   last two segments of 2160p. It frees memory by calling `remove()` after a
   `QuotaExceededError` of `appendBuffer`. The ADR sets a quota and the error;
   Chromium's numbers are for the probes of step 1b.
5. **Fullscreen (step 6)**: the target is the container, not the video; in
   headless mode the viewport does not change and `Escape` does not leave it;
   the exit test leaves by `f`, the button or `exitFullscreen()`. The GUI
   handles `Escape` at the window.
6. **Picture-in-picture**: leave `requestPictureInPicture` undefined and
   `document.pictureInPictureEnabled` false or undefined: the skin renders no
   button, so the first view differs from Chromium's by that one button (and by
   nothing else once fullscreen has its button).
7. **The rendition depends on the player size**: hls.js caps the level to the
   player's size (1180 x 570 CSS px: 720p) and starts with the first level of
   the master (540p). The exit test and the budgets need a fixed viewport
   (1280 x 720 for the budgets).
8. **Keys `>` and `<` and the Speed menu set `playbackRate`** (1.25, 0.5 to
   2): the stored value must work without error (M14 stores it; the pitch and
   the speed are backlog). The Speed menu is visible to the user.
9. **Native HLS** stays a later feature, but it is what Chromium 148 itself
   does when hls.js is not usable (section 4), so a swb that sets `src` to an
   m3u8 and answers code 4 shows the same dialog as a Chromium that cannot play
   HLS natively.

**Open questions for the ADR.**

- Overlapping appends. hls.js appended 720p segment 1 and then 360p segment 1
  over the same range (a down switch during a slow load); the element kept
  showing 720p there (`resize` events, section 3.9). Which coded frames
  Chromium keeps when a later append overlaps an earlier one (the playhead
  position? the next random access point?) decides what swb's track buffer
  does; probe it (step 1b).
- The reopening of an `ended` source by `appendBuffer` and `remove`, with the
  events and the `duration` that hls.js sets afterwards (section 3.9, the stall
  at the end of one run).
- `updatestart`, `update`, `updateend` per append: in Chromium an append of 2
  to 6 MB takes 5 to 28 ms from `updatestart` to `updateend`, 16 to 20 MB
  (4K) 32 to 47 ms, audio (100 KB) 2 ms; hls.js queues the next append on
  `updateend`. If swb's append takes longer on the page thread, the video
  decoder and the page stall; the ADR decides where the coded frame
  processing runs (a thread of the media pipeline, with the event posted
  back).
- Reads that must be cheap: the skin and hls.js read `currentTime` 5931 times,
  `paused` 4568 times, `buffered` 1324 times in a 51 s run.
- `waiting` fires on a seek inside buffered data (before `seeked`) and no
  spinner shows; the events and their order in swb must equal Chromium's.
- `timestampOffset` -0.0427 with `appendWindowStart` 0: the first frame's PTS
  (0.0427 s) is mapped to 0.
- The quality menu removes the future range in the task of the click: the
  pipeline must not play the removed range.
- Frame size changes inside one buffer (960 x 540 to 1280 x 720 to 640 x 360
  to 1920 x 1080 to 3840 x 2160): `resize`, a new decoder configuration without
  a glitch, and the painted video's size.

## 9. APIs (step 1b)

Step 1b measured the APIs behind the player in Chromium 148 (Playwright
1.60, `chromium-headless-shell`, muted: Playwright passes `--mute-audio`) and
made the test streams for them. Base 2a40d32. Each probe file ran three times
with equal output (the rows that depend on time are rounded, floored to 0.1 s
or lists of events in order). swb ran each file with `--with-swb` (release
build with the `media` feature). No engine code changed. The tool changes and
the commands are in docs/testing.md ("Media Source Extensions, workers, text
tracks, fullscreen").

### 9.1 Summary

- **Test streams**: `fixtures/media/mse/`, 41 files, 660 KB. Init and media
  segments of fragmented MP4 (H.264 High with B-frames, AAC-LC 48 kHz), video
  only, audio only and muxed; a second rendition at 480 x 360; a stream from
  10 s; a gap of 0.48 s; three corrupt segments; Mux's HLS layout with
  playlists. Generator `tools/media/generate.py` (new module
  `mse_streams.py`; `mp4info.py` lists boxes and time stamps). A 12 MB noise
  stream for the quota probes is made on request (not committed).
- **Probe files**: 10 files, 96 cases, 148 query rows (section 9.2). About half
  of the rows are tables (`isTypeSupported`, parser inputs, the members of
  the worker global) that the implementation can check line by line.
- **hls.js in this bundle has no worker by default.** The bundle of
  videojs.org (`16ceef560bbe020c.js`, hls.js 1.7.4) starts its transmuxer
  worker only when `config.workerPath` is set or `typeof
  __HLS_WORKER_BUNDLE__ == "function"`; that name is not defined in any file
  of the fixture. So the hero transmuxes on the main thread (step 1a's log
  confirms it, section 3.11). The only `new Worker` in the fixture's scripts
  is Sentry's replay compression worker (`new Blob([source])`, a classic
  worker with a `{id, method, arg}` protocol). The probes cover both
  patterns; the owner moved workers to the backlog after this report.
- **Chromium has `MediaSource`, not `ManagedMediaSource`** (`typeof` is
  `undefined`), so hls.js takes `MediaSource`. `MediaSourceHandle` and
  `MediaSource.canConstructInDedicatedWorker` (true) exist: a worker can make
  the `MediaSource` and give its handle to the page (`video.srcObject =
  handle`); hls.js uses that only with its experimental worker mode.
- **swb today**: every MSE row differs (no `MediaSource`); the worker rows
  differ where a script must run or an event must come (section 9.9).

### 9.2 The probe files

| File | Cases | Rows | Local |
|---|---|---|---|
| `mse-support.json` | 6 | 8 | |
| `mse-lifecycle.json` | 9 | 21 | |
| `mse-buffers.json` | 14 | 14 | |
| `mse-playback.json` | 11 | 15 | |
| `mse-quota.json` | 5 | 5 | `out/media-local/` (noise streams) |
| `mse-real.json` | 2 | 2 | `fixtures/js/videojs/files/` |
| `workers-modules.json` | 5 | 5 | |
| `workers-hls.json` | 15 | 15 | |
| `vtt-tracks.json` | 13 | 13 | |
| `fullscreen-api.json` | 16 | 50 | |

(One row is one `js` query: a case often returns one object with 5 to 30
values, so a row stands for many checks.) The test streams: docs/testing.md.

### 9.3 Media Source Extensions: what Chromium does

**Type support** (`MediaSource.isTypeSupported`, 132 strings in
`mse-support.json`). The decisive rows for H.264 and AAC in MP4:

| Input | Answer |
|---|---|
| `avc1.XXXXXX` (six hex digits, any profile and level that the probe tried, also `640000`, `6400ff`, `f4001e`), `avc3.640020` | true |
| `avc1` without digits | false |
| `mp4a.40.2`, `mp4a.40.5`, `mp4a.40.29`, `mp4a.67` | true |
| `mp4a.40.1`, `.3`, `.34`, `.42`, `mp4a`, `mp4a.40`, `.69`, `.6B`, `.A5` | false |
| `flac`, `opus` in `audio/mp4` | true; `ac-3`, `ec-3`, `vorbis`, `alac`: false |
| `video/mp4; codecs="avc1.640020,mp4a.40.2"` and the other order; `avc1.640020,avc1.64001e` | true |
| `video/mp4` and `audio/mp4` without `codecs` | false |
| Mux's five video strings (`640020`, `64001f`, `64002a`, `640033`, `640034`) and `mp4a.40.2` | true |
| `hvc1`, `hev1`, `dvh1` | false (this build has no H.265) |
| AV1, VP9 in MP4 (`vp09.00.10.08`); `vp8`, `vp9` in WebM | true (AV1 and VP9 are out of M15) |
| `video/mp4; codecs="vp9"`, `"vp8"` (not `vp09`) | false |
| `audio/aac`, `audio/mpeg`, `video/mp2t`, `video/mp2t; codecs="avc1.64001e,mp4a.40.2"` | true; `audio/mp3`, `audio/mpeg; codecs="mp3"`, `audio/mp2t`: false |
| `application/x-mpegURL`, `application/vnd.apple.mpegurl`, DASH, Ogg, Matroska, QuickTime, 3GPP, `text/vtt` | false |

Syntax: the type and the parameter name are case-insensitive; codec names
are case-sensitive in the prefix (`AVC1.64001E` false) but not in the hex
digits (`avc1.4D4028` true); the quotes are optional, single quotes give
false, **a missing closing quote still gives true**; white space around `;`,
`=` and inside the quotes is ignored; a list may have spaces after the comma;
a trailing or leading comma gives false; an empty list false; other
parameters are ignored (`profiles`, `x=y`); `;;` and a trailing `;` are
accepted; a NUL byte, a 100,000-character codec and non-ASCII give false;
`isTypeSupported()` with no argument and with a Symbol throw `TypeError`,
`undefined`, `null`, numbers, arrays and objects give false (the argument is
converted to a string first: `{toString(){return "video/mp4"}}` gives false
only because `codecs` is missing). hls.js checks `video/mp4;codecs=avc1.42E01E,mp4a.40.2` (no quotes, no
space; the codecs of its probe are `avc1.42E01E,mp4a.40.2`,
`av01.0.01M.08`, `vp09.00.50.08`), `audio/mp4;codecs=mp4a.40.2`,
`audio/mpeg` (true), `audio/mp4; codecs="ac-3"` (false) and the functions
`SourceBuffer.prototype.remove` and `changeType`.

**Source and buffer objects.** `MediaSource.prototype` has `activeSourceBuffers`,
`addSourceBuffer`, `clearLiveSeekableRange`, `duration`, `endOfStream`,
`readyState`, `removeSourceBuffer`, `setLiveSeekableRange`, `sourceBuffers`
and `onsourceclose/ended/open` (and `handle` in a worker); `SourceBuffer`:
`abort`, `appendBuffer`, `appendWindowStart/End`, `buffered`, `changeType`,
`mode`, `onabort/error/update/updateend/updatestart`, `remove`,
`timestampOffset`, `updating`. No `appendBufferAsync`, no `BufferedChangeEvent`.
`SourceBufferList` has `length`, `onaddsourcebuffer`, `onremovesourcebuffer`
and index access, no `item()`. A new `MediaSource` has `readyState`
`"closed"`, `duration` NaN; `addSourceBuffer`, `duration=`, `endOfStream`,
`setLiveSeekableRange` throw `InvalidStateError`; `removeSourceBuffer({})`
throws `TypeError`. `URL.createObjectURL(ms)` gives `blob:ORIGIN/UUID`; it
cannot be fetched (`TypeError`).

**Attach and open** (`lifecycle-events`, `sourceopen-timing`,
`object-url-lifecycle`):

| Step | Observed |
|---|---|
| `video.src = url` | synchronous: `ms.readyState` `closed`, `networkState` 3 (NO_SOURCE); still `closed` after a microtask and after `setTimeout(0)` |
| first events | `loadstart`, then `sourceopen` as a later task: `ms.readyState` `open`, `networkState` 2, `readyState` 0, `duration` NaN |
| revoke before `src` | `loadstart`, `error` code 4 (`MEDIA_ELEMENT_ERROR: Format error`), the source stays `closed` |
| revoke right after `src` | the same error |
| one source on two elements | the first keeps it; the second gets error code 4 |
| reuse after `removeAttribute("src")` + `load()` | `sourceclose` fires; a second element gets error code 4 (a source can be attached once) |
| `removeAttribute("src")` while open | `abort`, `removesourcebuffer`, `sourceclose`, `emptied`; buffers are removed, `buffered` throws `InvalidStateError` |
| `addSourceBuffer` | `addsourcebuffer` on the list; `mode` `segments`, `updating` false, `timestampOffset` 0, window 0..Infinity |

`addSourceBuffer` errors: unsupported type and `null`: `NotSupportedError`;
`""` and no argument: `TypeError`; `video/mp4` without codecs:
`NotSupportedError`; after `endOfStream`: `InvalidStateError`. Chromium
allows 2 video buffers and 35 buffers in all in the probe (no limit hit with
30 extra audio buffers); an audio codec in `video/mp4` is accepted.

**Append** (`append-events`, `append-busy-and-abort`):

- `appendBuffer` returns at once with `updating` true; events `updatestart`
  (`updating` true), `update`, `updateend` (both with `updating` false).
  `ArrayBuffer`, typed arrays and `DataView` are accepted (also empty ones,
  with the three events); a string, `null`, an array and no argument throw
  `TypeError`. The buffer is detached by the call.
- A second `appendBuffer`, `remove`, `timestampOffset=`, `mode=`,
  `appendWindow*=`, `changeType`, `ms.endOfStream()` and `ms.duration=`
  while a buffer is updating throw `InvalidStateError`; `buffered` and
  `abort()` do not. `abort()` while updating fires `abort` then `updateend`
  (no `update`), `updating` false; on an idle buffer it fires nothing.
- Two buffers update independently (`v.updatestart`, `a.updatestart`, ...).
- An init segment alone gives `durationchange` (NaN to **Infinity**),
  `resize`, `loadedmetadata`; `readyState` 1, `videoWidth` 320,
  `buffered` empty. The first media segment (1 s) gives `loadeddata`,
  `canplay`, `canplaythrough` at once (`readyState` 4, paused at 0 with the
  data starting at 0.08 s). The `duration` stays Infinity until
  `endOfStream()` (then the highest buffered end) or `ms.duration = x`.
- `abort()` resets the parser: after it, a media segment without a new init
  segment is accepted (the init segment's state stays); `abort()` in the
  middle of a segment drops the partial bytes (the buffered range keeps the
  frames parsed so far: 0.08 to 0.12 s for 5000 bytes), and appending the rest
  gives `error` (`updatestart,error,updateend`) because it no longer starts at
  a box. `timestampOffset` and `mode` throw `InvalidStateError` while a
  segment is partly parsed.
- A segment may arrive in several appends (partial boxes are kept between
  appends: the init segment cut at byte 100 works).

**`endOfStream`** (`end-of-stream`, `duration`):

| Call | Observed |
|---|---|
| `endOfStream()` with data | `sourceended`, `readyState` `ended`, `duration` = highest buffered end (2.08), `durationchange`; a second call throws `InvalidStateError` |
| append after it | the source opens again (`sourceopen`), `duration` grows with the data |
| `endOfStream("network")` | `sourceended`; `video.error` code 2 `...EOS_STATUS_NETWORK_ERROR`; `networkState` 1 |
| `endOfStream("decode")` | code 3 `...EOS_STATUS_DECODE_ERROR` |
| `endOfStream("bogus")`, `("")` | `TypeError` |
| with no data | `sourceended`, then `video.error` code 4, `readyState` `closed` (as an unsupported source) |
| init segment only | `ended`, duration Infinity (no frames), `canplay` fires |
| video 2.08 s and audio 1.003 s | duration 2.08; `video.buffered` [0.08, 2.08] (the ended source extends the shorter buffer) |
| `ms.duration = 10` | `video.duration` 10, `buffered` unchanged, `seekable` [0, 10] |
| `ms.duration = 1.5` below the buffered end | `InvalidStateError` (remove first); after `remove(2, Infinity)` the duration can be 2 |
| `duration = NaN`, `-1` | `TypeError`; `0` with data: `InvalidStateError` |
| `setLiveSeekableRange(2, 8)` | accepted; `seekable` stays [0, 30] while the duration is 30 |

**`buffered`** (14 cases in `mse-buffers.json`). Times are the presentation
times; the first frame of the B-frame streams is at 0.08 s.

- Segments in order or out of order give the union of the segment ranges;
  `[0.08,1.08]` plus `[2.08,3.08]` stay two ranges, and filling the gap
  merges them. The end of a range is the end of the last frame (start +
  duration); **adjacent ranges merge when the gap is at most one frame (0.04 s
  here)**: a shift of 0.04 s gives `[0.08,2.12]`, 0.05 s gives two ranges.
  Playback crosses only the merged ones (section 9.4).
- Appending the same segment again changes nothing. A segment shifted by
  +0.5 s with `timestampOffset` replaces the overlapped frames from its key
  frame on: `[0.08,1.08]` + `[1.08,2.08]` + the second one at 1.58 gives
  `[0.08, 2.58]`. A segment 0.02 s later replaces from its key frame and
  leaves `[0.08, 1.10]`.
- Audio and video buffers: the element's `buffered` is the **intersection** of
  the active buffers that have data (audio `[0,3.008]` and video `[0.08,4.08]`
  give `[0.08,3.008]`); a buffer with an init segment and no data makes it
  empty; a buffer without an init segment is ignored for `buffered` but
  `readyState` stays 0 until every buffer has one. After `endOfStream` the
  element's range runs to the duration (`[0.08,4.08]`).
- A muxed buffer gives `[0, 4.08]` (the audio starts at 0, the video at
  0.08).
- A non-zero start (10 s): `[10, 12.08]`, `readyState` 1 at `currentTime` 0
  (nothing buffered at the playhead), `seekable` `[0, 12.08]`; playing does
  not move the time.
- `timestampOffset`: any finite number, also negative; a string is converted
  (`"2"` gives 2), `null` gives 0, `undefined`, NaN, Infinity throw
  `TypeError`. Frames that end before 0 after the offset are dropped
  silently (the append succeeds, the range is unchanged). An offset of
  -0.08 puts segment 1 (1.08 to 2.08) at `[1, 2]`.
- `mode = "sequence"`: the offset follows the previous group end: with the
  order segment 2, 0, 3, 1 the ranges are `[0,1]`, `[0,2]`, `[0,3]`, `[0,4]` and
  `timestampOffset` shows -2.08, 0.92, -1.08, 1.92. Switching back to
  `"segments"` works between segments. After `abort()` the offset stays and
  the next segment continues at the group end.
- Append windows: a frame is kept when it lies inside `[start, end)`,
  whole GOPs from a key frame: window 0.5 to 1.5 keeps `[1.08, 1.48]`;
  window start 1.1 keeps nothing of segments 0 and 1 (the GOP at 1.08 starts
  before 1.1); the
  start must be below the end (`TypeError` otherwise, also for a start of
  -1, NaN and an end of 0); the window applies after `timestampOffset`.
- `remove(start, end)`: events `updatestart`, `update`, `updateend`; frames
  in the range go **and the frames that depend on them up to the next key
  frame**: `remove(1.5, 2.5)` leaves `[0.08,1.48]` and `[3.08,4.08]`;
  `remove(1.5, 1.52)` leaves `[0.08,1.48]` and `[2.08,4.08]`;
  `remove(2, Infinity)` leaves `[0.08, 2]`. Invalid ranges
  (`end <= start`, negative start, NaN, a missing `end`) throw `TypeError`.
  A range beyond the buffer is a no-op with the three events. After
  `remove(0, Infinity)` the next media segment is accepted without a new init
  segment. `remove` of the playhead's range does not change `currentTime` or
  `readyState` at once.

**Errors** (`append-errors`, `append-after-error`):

| Input | Result |
|---|---|
| media segment before any init segment | `updatestart`, `error`, `updateend`; `video.error` code 4 `CHUNK_DEMUXER_ERROR_APPEND_FAILED: RunSegmentParserLoop: stream parsing failed`; source `closed`, buffers removed |
| 4096 random bytes or zeros as the first append | the same |
| an audio init segment in a video buffer | code 4 `audio object type 0x40 does not match what is specified in the mimetype` |
| an init segment whose tracks do not match the buffer's type (muxed in a video-only or audio-only buffer, audio-only in a video buffer, video-only in a muxed-type buffer) | `error` at the init segment; code 4 and a closed source where the probe read it |
| random bytes after a good init segment | `error`; code 3, source `ended`, buffers stay but later `appendBuffer` throws `InvalidStateError` |
| 1500 random bytes in the `mdat` | code 3 `Failed to prepare video sample for decode` (at the append, not at the decode) |
| `mdat` cut in half | the frames that are complete go in (`[1.08,1.48]`), then the next append fails with code 3 |
| `moof` that claims 16 MB | no error; the parser waits for more bytes; nothing is buffered |
| init segment twice | accepted (no event); the media segment after it works |
| init segment of another rendition, then its segment | accepted |
| segment of the other rendition without its init segment | accepted (the frame size is not checked) |

After a code 3 error the `MediaSource` is `ended`, `sourceBuffers` keeps the
buffer, `buffered` still answers, the mode is unchanged.

**`changeType`** (`change-type`): the same type, another H.264 profile,
an audio type and a WebM type on a buffer that has data all return without an
error (the check is only that the type is supported); an unsupported type
gives `NotSupportedError`; `""` and no argument `TypeError`; while updating
`InvalidStateError`. After `changeType` and a new init segment of 480 x 360
the data is accepted and `videoWidth` stays 320 until the first frame of
the new size is shown (section 9.4); the same without `changeType` (an init
segment may follow any time).

### 9.4 The element while data arrives

(`mse-playback.json`; times floored to 0.1 s or rounded to 0.25 s.)

| Situation | Observed |
|---|---|
| after the init segment | `readyState` 1, `networkState` 2; events `durationchange`, `resize`, `loadedmetadata` |
| after the first 1 s segment | `loadeddata`, `canplay`, `canplaythrough`, `progress` at once; `readyState` 4 at `currentTime` 0 though the data starts at 0.08 s |
| `play()` | `play`, `playing`; time advances in real time |
| the data ends (buffer end 1.08) | `waiting` with `readyState` 2 at `currentTime` **about 0.96 to 0.98**, i.e. 0.1 s before the buffered end; the time stays; no `stalled` |
| a segment arrives | `canplay`, `playing`, `canplaythrough`, `progress`; playback goes on |
| gap in the buffer (`[0.08,2.08]` then `[2.56,4.56]`) | `waiting` at 1.96, `readyState` 2, **no skip for 6 s**, `ended` never fires |
| gap of 0.04 s or less | merged, crossed; 0.05 s or more: playback stops 0.1 s before the gap |
| `endOfStream`, play to the end | `pause` then `ended` at `currentTime` = duration (4.08); `played` `[0, 4.08]`; `readyState` stays 4 |
| `readyState` with the buffer `[0.08,2.08]` | 4 at 0, 0.08, 0.5, 1, 1.5, 1.9 and 2.0; 1 (`seeking` true, `currentTime` kept) at 2.05, 2.079 and 2.08 (a seek within 0.03 s of the end waits for data) |
| seek into the unbuffered range | `seeking` fires, `readyState` 1, `seeking` stays true; data elsewhere does not end it; when the data at the target arrives: `seeked`, `canplay`, `canplaythrough` (while playing: also `waiting` before, `playing` after) |
| seek target beyond the data with `duration` Infinity | `currentTime` is set to the last buffered end (2.08); with `duration` set to 4.08 it stays 2.5 |
| a new init segment (480 x 360) and its segment while playing | no stall, no `waiting`; `resize` fires when the first frame of the new size is shown (`currentTime` 1.07, the segment boundary), `videoWidth` changes then, not at the append |
| the same after `changeType` | the same; `resize` at 2.07 for a segment appended later |
| audio-only `MediaSource` on `<audio>` | `loadedmetadata`, `canplay`, `playing`, `ended` at 2.005 |

Frames at paused times (`frames-at-paused-times`): four videos fed from the
four 1 s segments and seeked to 0.5, 1.5, 2.5 and 3.5; the pixel rows record
RGB values at eight points of each frame (the picture is `testsrc2`; the
values are in the probe output). `currentTime` equals the seek target and
`readyState` is 4 in all four.

**Real Mux segments** (`mux-segments-in-media-source`): the first video
segment (95 frames, 810 KB, `tfdt` 3840) and two audio segments of the stream
of videojs.org: video `buffered` `[0.043, 4.005]`, audio `[0, 8]` (two 4 s
segments), element `[0.043, 4.005]`; `resize` and `loadedmetadata` after the
first media segment; at `currentTime` 1 `readyState` 4 and the size 960 x
540; after `endOfStream` the duration is 8. A second audio segment of the
other bit rate over the first changes nothing. So the `uuid` boxes in the
`moof` and the irregular durations are accepted.

### 9.5 Quota and eviction

(`mse-quota.json`; 640 x 360 noise video, 1 s GOPs of 3 MB; noise audio of
32 KB a second; `mode = "sequence"`.)

| Measure | Result |
|---|---|
| video buffer: appends accepted before `QuotaExceededError` | 50 appends, 149.3 MiB (the segment bytes); the 51st (3.2 MB) throws **synchronously from `appendBuffer`**, no `error` event, the source stays open |
| audio buffer | 334 appends of 31.9 KB, 10.4 MiB, then `QuotaExceededError` |
| the two buffers | independent: video full does not stop audio and the reverse |
| `remove(0, 1)` on a full buffer | one more append fits (`[1, 51]`), the next throws again |

What an append evicts when the buffer is full (`eviction-after-current-time`;
the buffer holds `[0, 50]`, `currentTime` set by a seek; each append is one
1 s GOP; "ok" means the append was accepted):

| `currentTime` | Appends that fit before the next `QuotaExceededError` | Buffered after them |
|---|---|---|
| 0 and 0.5 | 0 | `[0, 50]` |
| 1 | 1 | `[1, 51]` |
| 2 | 2 | `[2, 52]` |
| 3.5 | 3 | `[3, 53]` |
| 10, 25, 45, 49 (5 appends tried) | 5 | `[5, 55]` |

So the eviction runs inside `appendBuffer`, removes from the start of the
buffer, takes whole GOPs, only enough for the new data (one GOP per
append here), and **never the GOP that contains `currentTime`** (nothing at
0.5; the key frame at 1 is the limit for a playhead at 1 to 1.99). There
is no extra back buffer: with the playhead at 10 s the data from 0 to 9 s
is the first to go.

### 9.6 Dedicated workers

(`workers-modules.json`, `workers-hls.json`; extends `web-workers.json`.)

**What hls.js and Sentry do.** hls.js (when it uses a worker): `new
Blob(["var exports={};var module={exports:exports};function
define(f){f()};define.amd=true;(" + bundle.toString() + ")(true);"], {type:
"text/javascript"})`, `URL.createObjectURL`, `new Worker(url)`; messages
`{cmd, data}`, answers `{event: ...}` with a transferred `ArrayBuffer`.
Sentry's replay worker: `new Blob([source])` (type `""`), `new Worker(url)`,
`postMessage({id, method, arg})`, answer `{id, method, success, response}`,
`TextEncoder`, a first `{id: undefined, method: "init", success: true}`
message from the worker at start. Chromium: both work; a `Blob` of any type
(none, `text/plain`, `text/html`, `application/json`) runs as a classic
worker script; messages still go after `URL.revokeObjectURL(url)`; a URL
revoked right after the constructor still loads, one revoked before it gives
an `error` event (an `ErrorEvent` with an empty message).

**The worker global** (`worker-global-members`, `worker-own-property-names`).
The global is a `DedicatedWorkerGlobalScope` (prototype chain
`DedicatedWorkerGlobalScope`, `WorkerGlobalScope`, `EventTarget`, `Object`),
`self === globalThis === this`. 334 own names. Absent: `window`, `document`,
`localStorage`, `sessionStorage`, `Image`, `Audio`, `HTMLElement`, `Node`,
`SharedWorker`, `SharedArrayBuffer` (not cross-origin isolated),
`ManagedMediaSource`, `ononline`, `onoffline`. Present (typeof function or
object): `postMessage`, `close`, `onmessage`, `onmessageerror`, `onerror`,
`location` (`WorkerLocation`; for a Blob worker `protocol` is `blob:`),
`navigator` (`WorkerNavigator`: `userAgent`, `language` `en-US`,
`languages`, `hardwareConcurrency`, `onLine` true, `platform`, `locks`,
`mediaCapabilities`, `storage`, `permissions`, ...), `performance` (`now`,
`timeOrigin`, `mark`, `getEntries`, `toJSON`), `crypto` (`subtle`,
`getRandomValues`, `randomUUID`), `fetch`, `XMLHttpRequest`, `WebSocket`,
`EventSource`, `setTimeout`, `setInterval`, `queueMicrotask`,
`structuredClone`, `requestAnimationFrame`, `importScripts`, `atob`, `btoa`,
`TextDecoder` (labels `utf-8`, `utf-16le`, `latin1` and `ascii` give
`windows-1252`), `TextEncoder`, `URL`, `Blob`, `File`, `FileReader`,
`FileReaderSync`, `FormData`, `Headers`, `Request`, `Response`,
`AbortController`, `MessageChannel`, `BroadcastChannel`, `Worker`,
`MediaSource`, `MediaSourceHandle`, `OffscreenCanvas`, `ImageData`,
`createImageBitmap`, `WebAssembly`, `Atomics`, `Intl`, `caches`,
`indexedDB`, the streams, `CompressionStream`. `isSecureContext` true,
`crossOriginIsolated` false, `origin` the page's origin, `name` the option's
name. `performance.timeOrigin + performance.now()` is within 50 ms of
`Date.now()`. `console` has `log`, `warn`, `error`, `debug`, `info`, `dir`,
`table`, `group` and the rest.

**Module workers** (`module-*`): `new Worker(url, {type: "module"})` runs
static `import` (named, default, namespace), top-level `await`,
`import.meta.url`; `this` is `undefined`; `importScripts` is a function that
throws `TypeError: Failed to execute 'importScripts' on
'WorkerGlobalScope': Module scripts don't support importScripts().` Dynamic
`import()` works in classic and module workers. Failures: a missing import,
a syntax error in a module, a missing export and a module with a text MIME
type all fire a plain `Event` `error` on the Worker (no `message`,
`filename`, `lineno`); a top-level `throw` and a classic worker with an
`import` statement fire an `ErrorEvent` (`Uncaught SyntaxError: Cannot use
import statement outside a module`, line 1, column 1). `{type: "bogus"}` and
`{credentials: "bogus"}` throw `TypeError`. A message that the page posts
before a module's top-level `await` ends is **lost** if the listener is set
after the `await`.

**URL kinds** (`worker-url-kinds`): relative and absolute same-origin, `blob:`
(any type), `data:` (text and base64; `location.protocol` is `data:`) work;
another origin, `javascript:`, `about:blank` and `file:` throw
`SecurityError`; `new Worker()` `TypeError`; `new Worker("http://[bad")`
`SyntaxError`; `new Worker("")` loads the page itself as a script (`Unexpected
token '<'`); an object with `toString` is accepted.

**Messages** (`transfer-large-buffers`, `message-order-three-parties`,
`first-message-timing`):

- A 32 MB buffer goes there and back by transfer and a 64 MB buffer comes from
  the worker; the sender's buffer is detached (`byteLength` 0) at the call.
  Without a transfer the buffer is copied. **A typed array that is a view of a
  larger buffer is cloned with the whole buffer** (`bufLen` 1000 for a view of
  bytes 100 to 200): a transfer list with the view's buffer sends only the
  buffer. `DataView` and `BigInt64Array` keep their type, offset and length.
- Errors: the same buffer twice in the list, a non-transferable value (also a
  typed array itself in the list) and a function, symbol, DOM node or proxy
  in the message throw `DataCloneError`; a buffer already detached is not an
  error; `SharedArrayBuffer` does not exist.
- Order: messages of one sender to one worker arrive in order. Port messages
  between two workers arrive in order per port; across workers there is no
  fixed order (in the probe each worker's list was in order).
- Timing: the page's messages posted before the worker script ran are queued
  and delivered in order (a 200 ms busy script at the start). A message that
  the worker posts at start is **dropped** when the page adds its listener
  in a later task (`addEventListener` and `onmessage` both); with the
  listener added in the same task as the constructor both arrive. Worker
  messages during a busy page task are delivered after it.
- `postMessage` accepts `WebAssembly.Module`, `Blob`, `File`, `ImageData`,
  `RegExp`, `Error`, `DOMException`, `DOMRect`, `DOMMatrix`; `OffscreenCanvas`,
  `URL`, `Headers`, `EventTarget`, `AbortSignal`, an untransferred
  `MessagePort` and a `ReadableStream` throw `DataCloneError`. No input
  made `messageerror` fire.

**Errors, `close`, `terminate`** (`message-handler-exception-and-events`,
`close-and-terminate`, `nested-workers`):

- An exception in a message handler fires an `ErrorEvent` on the Worker object
  (`message` `Uncaught Error: handler boom`, `lineno`, `colno`, the Blob URL
  as `filename`, `error` null, `bubbles` false, `cancelable` true) and the
  page's `window` gets an `error` event with the same text; the worker keeps
  running (the next messages are handled). A thrown string gives `Uncaught a
  string`; `undefinedFunction()` gives `Uncaught ReferenceError`. An unhandled
  rejection fires `unhandledrejection` in the worker and nothing on the
  page. `self.onerror` that returns true stops both events. An exception at
  the top level after `onmessage` was set fires the error; the worker stays
  alive.
- `close()`: messages posted before it and the rest of the task still go out
  (`after close (same task)`), later messages from the page are not handled;
  timers stop. `terminate()` returns at once (under 100 ms) also in an
  endless loop; later `postMessage` does not throw; a second `terminate()` is
  fine; an interval timer stops at once; a worker in `for (;;)` at load never
  answers and the page runs on.
- A worker can make workers (`Worker` is a function there); a Blob worker
  cannot make a worker with a relative URL (`SyntaxError`); a file worker
  resolves it against its own URL. After the parent's `terminate()` nothing more
  arrived from the chain.
- 120 workers from one Blob URL all started within 8 s and echoed; no limit.
- Blob URLs: a worker can `fetch` and `XMLHttpRequest` a page's Blob URL and
  its own; the page can fetch the worker's; a revoked URL gives `TypeError`.
- Timers in a worker: `sync`, microtask, promise, `timeout0`, `timeout1`;
  eight nested `setTimeout(0)` were not clamped.

### 9.7 WebVTT and text tracks

(`vtt-tracks.json`, 13 cases; the text goes in through `<track src=blob:>`.)

**Parser** (98 inputs; each result is the list of cues with `id`, times,
text and settings):

- Header: `WEBVTT` followed by nothing, a space or a tab then text is valid;
  `WEBVTTx`, `webvtt`, no header and an empty file give `error` (`readyState`
  3); a single BOM is skipped, two BOMs give an error; the header with no
  cues gives 0 cues. CR LF, CR and mixed line ends work.
- Cues: ids, and a cue without a blank line before it, work; a first line that
  contains `-->` is no id (the cue then has none); a cue text ends at a blank line or at a line that has
  `-->` (a text `this --> is text` gives an empty cue). `NOTE`, `STYLE` and
  `REGION` blocks are skipped (also after a cue); `NOTEx` is an ID. A text
  line of spaces only is part of the text. A NUL becomes U+FFFD.
- Timings: `mm:ss.ttt` and `hh:mm:ss.ttt` (hours of 1 or 3 digits and more:
  `100:00:00.000` is 360000 s); `1:00.000` (one digit minutes), `00:1.000`
  (one digit seconds), two or four fractional digits, no fraction, a comma,
  minutes or seconds above 59, `->` and a negative time all make the cue
  vanish (the block is skipped, later cues load). No spaces around `-->`
  and tabs work. End before start gives a cue with `endTime` < `startTime`
  (kept); end equal to start is kept. Cues are sorted by start time (a
  later cue listed first comes second in `cues`); equal starts keep the
  file order.
- Settings: `line:3`, `line:-2`, `line:50%` (the value 50, `snapToLines`
  false), `line:2.5` accepted; `line:150%` and `line:3,middle` leave `auto`;
  `position:10%` gives 10, `position:10` and above 100 % give `auto`;
  `size:80%` gives 80, over 100 gives 100; `align` takes `start`, `end`,
  `left`, `right`, `center`; **`align:middle` gives `center`**; `vertical`
  takes `rl` and `lr`, `tb` gives `""`; several settings in one line work; an
  unknown setting and one without a colon are ignored; the last of two
  equal settings wins. **`line:3,center` and `position:10%,line-left` (a
  value with an alignment) are ignored as a whole**: `line` and `position`
  stay `auto`. `VTTCue` has no `lineAlign`, `positionAlign` or `region` in
  this build (an assignment makes a plain property).
- Text: `cue.text` is the raw text (tags and entities as written);
  `getCueAsHTML()` gives a fragment: `<b>`, `<i>`, `<u>`, `<ruby>`, `<rt>`
  as elements; `<c.red.big>` a `span` with `class="red big"`; `<v Bob>` a `span
  title="Bob"` (and `class` for `<v.loud Alice>`); `<lang en-GB>` a `span lang`;
  `<00:01.000>` a processing instruction `<?timestamp 00:00:01.000?>`;
  an unknown tag drops the element and keeps the text; an unclosed tag is
  closed; `<b><i>a</b></i>` gives `<b><i>a</i></b>`; `&amp; &lt; &gt; &nbsp;
  &lrm; &rlm; &copy; &#65; &#x42;` are decoded (`&copy;`, `&#65;` too), a bare
  `&`, an unknown entity and `&amp` without the semicolon give `&amp;`;
  raw `<` and `>` characters in text are dropped with what follows (`1 < 2 >
  0` gives `1  0`).
- 2000 cues load; a 5000 character cue text is kept.
- `VTTRegion` does not exist in this build (`typeof` is `undefined`):
  `REGION` blocks and `region:` settings are accepted and ignored.

**`<track>` loading** (`track-loading`, `track-attributes-and-order`):

| Case | Observed |
|---|---|
| inserted, no mode set | `readyState` 0, `mode` `disabled`, no load, `addtrack` only |
| mode `hidden` or `showing` set | load starts (`readyState` 0 right after the setter, 2 later); events: `addtrack` on the list, `change` on the list, `load` on the element; no `load` on the `TextTrack` |
| `default` and `kind` metadata | mode `hidden` after load; `subtitles`, `captions`, `chapters`, `descriptions` with `default`: `showing` |
| invalid or missing `kind` | `metadata` for a `kind` of another word (`bogus`), but `subtitles` when the attribute is missing; `METADATA` is accepted (case-insensitive) |
| `Content-Type` `text/plain` | loads |
| no `WEBVTT`, 404, no `src`, empty `src` | `error` event on the element, `readyState` 3, `cues` empty list |
| redirect, a server that answers after 400 ms | loads |
| cross-origin (the case server's second origin) | the video has no `crossorigin`: `error` (also with `Access-Control-Allow-Origin: *`); `crossorigin="anonymous"` on the video and the header `*`: loads; the same without the header: `error`; `use-credentials` with `*`: `error`; the page's markup (`crossorigin="anonymous"`, `kind="metadata"`, `default`, header `*`): loads, mode `hidden` |
| insertion of three tracks, two with `default` | `one:disabled`, `two:showing` (first default of the kind wins), `three:disabled`; one `change` event |
| `mode = "showing"` on one | `change`; the same value again: no event; `mode = "bogus"`: ignored |
| `track.remove()` | `removetrack` on the list |

`TextTrackList` has no `item()`, `getTrackById` yes. `HTMLTrackElement` has
`NONE`..`ERROR` constants 0..3, `kind`, `srclang`, `label`, `default`, `src`,
`readyState`, `track`; `TextTrack` has `kind`, `label`, `language`, `id`,
`mode`, `cues`, `activeCues`, `addCue`, `removeCue`, `oncuechange`;
`inBandMetadataTrackDispatchType` is absent; `VTTCue` has `align`,
`getCueAsHTML`, `line`, `position`, `size`, `snapToLines`, `text`, `vertical`
(no `region`, `lineAlign`, `positionAlign` as own accessors in this build;
the probe reads `null` for the last two).

The player's markup (`<video crossorigin="anonymous"><track kind="metadata"
label="thumbnails" src=".../storyboard.vtt" default>`) is the case
`thumbnails-pattern`: the track loads (`readyState` 2, `mode` `hidden`) when the
server sends `Access-Control-Allow-Origin`. Real `storyboard.vtt`:
36 cues of 0.996 s (the last `34.858 --> 35.954`), the text is the image URL
with `#xywh=x,y,284,160`, no gaps, `mode` `hidden`, `readyState` 2.

**`addTextTrack`, `VTTCue`**: `addTextTrack(kind, label, language)` gives a
track with mode `hidden` and no `<track>` element; `addtrack` fires on the
list as a later task (not before the next statement); a bad `kind` and no argument throw `TypeError`. `new VTTCue(start, end,
text)` needs three arguments (`TypeError` otherwise); NaN start throws,
`end < start` is accepted; defaults `line` `"auto"`, `position` `"auto"`,
`size` 100, `align` `"center"`, `snapToLines` true, `pauseOnExit` false.
Setters: `line` takes a number or `"auto"`, others throw `TypeError`;
`position` and `size` outside 0 to 100 throw `IndexSizeError`; `vertical`
and `align` ignore bad values; `startTime = NaN` throws. `addCue` of a cue
that is in another track moves it; `removeCue` of a cue that is not in the
list throws `NotFoundError`; `getCueById` gives the cue or `null`.

**Cue events on the media clock** (`mse`-independent, with a normal MP4):

- Paused at a given time, a cue is active from its start to its end, both
  inclusive (cues A 0.5 to 1, B 1 to 1.5, C 1.2 to 2, D 3 to 3.5): at 0.4 none;
  0.5 `A`; 1.0 `A,B`; 1.25 `B,C`; 1.5 `B,C`; 1.99 and 2.0 `C`; 2.5 none; 3.0
  and 3.5 `D`; 10 none.
- `cuechange` (on the track) fires once per change of the active set with
  `enter`/`exit` on the cues: playing from 0 gave `enter A` at 0.5, `exit A`
  and `enter B` at 1.0, `enter C` at 1.2, `exit B` at 1.5, `exit C` at 2.0,
  `enter D` at 3.0, `exit D` at 3.5. Each event came within 50 ms of its
  time (not at the 4 Hz of `timeupdate`).
- After a seek: one `cuechange` for the whole change, `exit` events before
  `enter` events, in cue order; a seek to the same set fires nothing.
- `disabled`: `cues` and `activeCues` are `null`, no events. `hidden` and
  `showing` fire the same events. A cue added while its time is current
  becomes active with a `cuechange`; removed: `cuechange`; `endTime`
  changed to before the playhead: the cue leaves without an event on the
  cue (the track's `activeCues` is updated).
- `pauseOnExit`: playback paused at the end of the cue.

### 9.8 Fullscreen

(`fullscreen-api.json`; one `evaluate` call is one user activation, so each
request is in its own query.)

| Topic | Observed |
|---|---|
| support | `document.fullscreenEnabled` true; `webkit` names (`webkitRequestFullscreen`, `webkitRequestFullScreen`, `webkitExitFullscreen`, `webkitCancelFullScreen`, `webkitFullscreenElement`, `webkitIsFullScreen`, `webkitfullscreenchange`) exist; `mozRequestFullScreen`, `msRequestFullscreen` and `webkitEnterFullscreen` on video do not; `requestPictureInPicture` exists in this build (swb reports it unavailable) |
| the promise | `requestFullscreen()` resolves with `undefined` **before** the `fullscreenchange` event; `exitFullscreen()` also |
| events | `fullscreenchange` (a plain `Event`, bubbles) fires on the element, then on the document, in one dispatch; handlers: capture on the document first, then the element's `onfullscreenchange`, the element's listener, `document.onfullscreenchange`, the document's listener; `webkitfullscreenchange` fires as well for the `webkit` call only (the standard call fires only `fullscreenchange`) |
| user activation | the first request needs and **consumes** it (`isActive` true then false); a second request without one rejects with `TypeError: Permissions check failed` and fires `fullscreenerror` on the element and the document; the activation comes back with the next `evaluate`/input |
| another element while fullscreen | resolves; `fullscreenchange` fires on the new element; `fullscreenElement` is the new one; exit goes back to the previous one one step at a time (`exitFullscreen` once per level: v, then other, then box) |
| a descendant | resolves; the event goes to the descendant then to the ancestor; exit returns to the ancestor |
| failures | not connected: `TypeError: Element is not connected` (`fullscreenerror` on the document); `navigationUI: "bogus"`: `TypeError`; `exitFullscreen()` when not fullscreen: `TypeError: Document not active` |
| allowed targets | `display: none` element, `<iframe>`, `<svg>`, `<html>`, `<body>`, a shadow host, a `<video>`, with a modal dialog open: all resolve; `fullscreenElement` of the document is the shadow host for an inner element |
| iframe | a same-origin `srcdoc` frame without `allowfullscreen`: `fullscreenEnabled` true in the frame and a request from inside resolves (the iframe element becomes the page's `fullscreenElement`, the frame's is the element); `exitFullscreen` from the frame resolves |
| `:fullscreen` | `#box:fullscreen`, `:fullscreen` and `:-webkit-full-screen` match the fullscreen element only (not `html`); `:root:has(:fullscreen)` matches the root while an element is fullscreen; an author rule `#box:fullscreen { background }` applies (an inline style wins over it) |
| style during fullscreen | `position: fixed`, `top/left/right/bottom: 0`, `width` and `height` of the viewport, `margin: 0`, `box-sizing: border-box`, `object-fit: contain`, `transform: none`, with the UA rules **`!important`**: an author `width`, `height` or `margin` does not apply; `background` from author rules applies; `html` gets `overflow: hidden`; other content stays laid out (`display` unchanged) but is covered; `scrollX` 0 |
| `::backdrop` | `getComputedStyle(el, "::backdrop")` has `position: fixed`, inset 0, `background-color: rgb(0, 0, 0)`; author rules for it (`background`, `opacity`, `border`) apply; it is covered by the element in the probe because the element fills the viewport |
| viewport | headless: `screen.width` x `screen.height` equals the viewport, `innerWidth`/`innerHeight` do not change, no `resize` event, `outerWidth` changes to 800 x 600 (the default window) during fullscreen; `matchMedia("(display-mode: fullscreen)")` is true |
| removal | removing the fullscreen element fires `fullscreenchange` on the document (target the document); moving it in the tree exits and fires on the element and the document; `display: none` set on it does nothing; replacing `body.innerHTML` exits with one event on the document; a `#hash` change does nothing |
| keys | **Escape and F11 do not leave fullscreen in headless Chromium** (the key events reach the page, `fullscreenElement` stays); a real click on a button whose handler requests fullscreen works (the user gesture) |

### 9.9 swb today

`--with-swb` of every file, release build with `media`, before any step 2
code:

| File | Cases that differ | Rows that differ | What swb does |
|---|---|---|---|
| `mse-support.json` | 6 of 6 | 8 of 8 | `MediaSource is not defined` (4 rows, `typeof` and the API surface included); the `canPlayType` row differs (HLS types: swb `""`, Chromium `"maybe"`) |
| `mse-lifecycle.json` | 9 of 9 | 21 of 21 | `MediaSource is not defined` |
| `mse-buffers.json` | 14 of 14 | 14 of 14 | the same |
| `mse-playback.json` | 11 of 11 | 15 of 15 | the same; the four pixel rows show the white page (no video) |
| `mse-quota.json` | 5 of 5 | 5 of 5 | the same |
| `mse-real.json` | 2 of 2 | 2 of 2 | the same; the storyboard case: `<track>` has no `track` |
| `workers-modules.json` | 5 of 5 | 5 of 5 | the M12 stand-in: the constructor checks pass, no script runs, no event comes, every list is empty |
| `workers-hls.json` | 15 of 15 | 15 of 15 | the same (`timeout message`, empty message lists); no worker global to list |
| `vtt-tracks.json` | 13 of 13 | 13 of 13 | `<track>` has no `track` (`Cannot set properties of undefined (setting 'mode')`, 10 rows) and the element no `textTracks` (3 rows) |
| `fullscreen-api.json` | 16 of 16 | 50 of 50 | no `requestFullscreen`, `exitFullscreen`, `fullscreenElement` (`... is not a function`); the pixel rows show the unchanged page |
| **total** | **96 of 96** | **148 of 148** | |

No row is equal: every case reads an API that swb does not have yet (the
M12 `Worker` stand-in checks its constructor arguments, never fetches or runs
the script, and never fires an event, so every case that waits for a message
times out after its own limit). These are the rows that the steps 3 to 6 turn
equal.

### 9.10 Spike: how FFmpeg handles a segment

`ffprobe -show_packets` on concatenations of an init segment and media
segments (FFmpeg 7.1.5):

| Input | Result |
|---|---|
| `v-2.m4s` alone | fails: `trun track id unknown, no tfhd was found`, `error reading header`; a media segment needs the `moov` before it |
| `v-init.mp4` + `v-2.m4s` | 25 packets with `pts`, `dts`, `duration` and key flag from the `moof`: first `dts` 2.000 (the `tfdt`), `pts` 2.080, 0.040 each, `K` on the first; frames in decode order, `pts` out of order for B-frames |
| `v-init` + `v-0` + `v-3` (a gap) | one packet list; the times come from each `tfdt` (3.000 after 0.920); no error; FFmpeg does not report the gap |
| `v-init` + `v-1-truncated` | warnings `Packet corrupt`, `Invalid NAL unit size`, `partial file`; 11 packets of 25 (as in Chromium: the frames that are complete) |
| `v-init` + `v-1-badsize` | warning `Broken file, trak/mdat not at top-level`; all 25 packets are returned (FFmpeg does not wait for 16 MB; Chromium waits and buffers nothing) |
| `v-init` + `v-0` + `vb-init` + `vb-1` | `Found duplicated MOOV Atom. Skipped it`: the second init segment is ignored; 50 packets, those of `vb-1` with the first stream's parameters |
| `start10` | `dts` 10.000, `pts` 10.080 (the `tfdt` is kept); audio from 10.000 |
| Mux's init + segment | `pts` in 1/90000 steps, irregular durations (3754, 850), `cts` offsets (11261, -850...) kept; `tfdt` 3840 (0.0427 s) |

So the mov demuxer gives coded frames (data, `pts`, `dts`, `duration`, key
flag) for one init segment plus the segments that follow it, in any order of
`tfdt`; it does not know the track buffers. A second init segment needs a new
demuxer instance and new decoder parameters (the `avcC` of the new `moov`).

### 9.11 Open questions for the ADR (step 2)

1. **Segment boundaries.** Chromium keeps partial boxes between appends and
   treats `moof` + `mdat` as the unit (an `mdat` cut short gives the frames
   that are complete). swb can scan the top-level boxes of the appended
   bytes (`size`, `type`, a 64-bit `largesize`), hold an incomplete box, and
   hand `ftyp`/`moov` to the init state and each `moof` with the `mdat`
   that follows to the coded frame parser. Which boxes between segments are
   skipped (`styp`, `sidx`, `emsg`, `prft`, `free`, `uuid`)? What does swb do
   with a `moof` whose `mdat` never comes (`badsize`: wait for the bytes; a
   bound on the held bytes)? `abort()` drops the partial box.
2. **Who parses the `moof`.** Option A: swb's own parser of `mfhd`/`traf`/
   `tfhd`/`tfdt`/`trun` (with the `trex` defaults of the `moov`) makes the
   frame table (data offset, size, duration, `cts` offset, flags) and FFmpeg
   only decodes; option B: a fresh `mov` demuxer on init + segment through
   the custom AVIO of ADR 0047 section 9.5. The spike shows B works but ignores
   a second `moov`, reports no gap, and reads `tfdt` itself; A keeps the
   decisions about `timestampOffset`, `appendWindow`, gaps and the one-frame
   merge threshold (0.04 s here) in swb's code.
3. **Coded frame processing.** The rules measured above: ranges merge at a
   gap of one frame; frames replace overlapped frames from the next key
   frame; `remove` takes the dependent frames up to the next key frame; the
   window cuts whole GOPs; `mode = "sequence"` sets the offset from the
   group end; frames before 0 after the offset are dropped. Per track
   (video, audio) there is one buffer; `buffered` of the element is the
   intersection of buffers that have data and extends to the duration after
   `endOfStream`.
4. **Eviction and memory.** Chromium: 150 MiB for video and about 10.4 MiB
   for audio per buffer (segment bytes), `QuotaExceededError` thrown by
   `appendBuffer`, eviction inside the append, whole GOPs from the start,
   never the GOP at `currentTime`. swb must also count its decoded frame
   budget (ADR 0047 section 9.6): do the compressed frames of the track
   buffers count against the 512 MiB byte budget of the media byte source,
   and does a SourceBuffer limit of 150 MiB per buffer fit when a page has
   several media elements?
5. **The pipeline's input.** The ADR 0047 pipeline reads a byte source; here
   the packets come from track buffers. A seek, a new init segment (new
   decoder parameters at the next key frame, `resize` when the first frame
   of the new size is shown, not at the append), a gap (stall at the buffer
   end minus 0.1 s, `waiting`, `readyState` 2), `readyState` 1 within 0.03 s
   of the buffered end, and `endOfStream` (duration = highest end) need
   rules for the demux thread that the ADR has to give.
6. **Events and `readyState`.** Order measured: `loadstart`, `sourceopen`;
   init: `durationchange`, `resize`, `loadedmetadata` (readyState 1); first
   segment: `loadeddata`, `canplay`, `canplaythrough` at once; end of data:
   `waiting` (readyState 2); after `endOfStream`: `pause`, `ended`.
7. **The worker global for hls.js and Sentry** (section 9.6): `self`,
   `postMessage` with transfer (a view clones its whole buffer), `onmessage`,
   `addEventListener`, `performance`, `TextEncoder/Decoder`, `crypto.subtle`
   (AES-128 in hls.js), `fetch`, `setTimeout`, `importScripts`, `close`,
   `location`, `navigator`, `console`, `Blob`, `URL.createObjectURL`
   (Blob URLs shared across threads), `Worker` (nested), and `MediaSource`
   only for the experimental worker mode.
8. **What a text track needs from the media clock.** Cue boundaries within
   50 ms of the time, so a timer on the next boundary, not the 250 ms
   `timeupdate`; seeks re-evaluate the active set; the events are
   `cuechange` per track and `enter`/`exit` per cue; `pauseOnExit` pauses
   the element at the cue end. The storyboard needs `track.cues` with the
   text and `#xywh` and nothing else (no rendering).
9. **Fullscreen in headless and tests**: the viewport does not change in
   Chromium's headless fullscreen (`screen` equals the viewport); the
   `:fullscreen` and `::backdrop` rules and the activation rule are the
   deliverable; Escape needs swb's own handling in the GUI.
10. **Is the hero's worker real?** Step 1a's log says whether
    `__HLS_WORKER_BUNDLE__` is defined at run time; if not, the first
    worker use on the page is Sentry's (after consent) and the exit test's
    worker checks come from the probe files, not the page.

## 10. What was done and what was not

**Done.** The fixture `fixtures/js/videojs-player` and its stream facts
(section 1); `capture --hls-all` (`tools/swbtools/hls.py`, `capture.py`,
`routing.py` with `Recorder.fetch_record`) and its tests
(`tools/tests/test_hls.py`); the slow replay (`routing.SlowRule`,
`parse_slow_rule`, `replay --slow`, `--init-eval`) and its tests
(`tools/tests/test_slow_replay.py`); the player log
(`tools/player/player-log.js`, `plog.py` with `tools/tests/test_plog.py`, the
scenarios in `tools/player/steps/`, `capture-steps.json`) and three runs of
each scenario in Chromium (idle, play to the end, seek, hover-timeline,
fullscreen, keys, auto-hide, menus, quality, the spinner under the slow
replay); one run each of the rate-limited rules, `delete`, `nocodecs`,
`traceAbsent`, the text track deletions and the non-bot user agent; the
budgets (`tools/player/player_budget.py`, three runs); swb's state on the
fixture, with and without the `media` feature; docs/testing.md.

**Not done.** swb's replay has no slow mode (section 2 says what it needs); the
audio of the stream was not looked at (no sound is played); the touch gestures
and the double click on the left and right regions were read in the script, not
measured; the 2160p rendition was not measured for CPU (the quality menu
reached it for 4 s); a real Chromium without the H.264 codecs was not
available, so "a Chromium that cannot play the stream" is the `nocodecs` run
(native HLS plays it); the GUI, `media-gui` and the hostile pages were not run
(no engine change). The three runs of a scenario are equal in calls and events;
the one-run measurements (rate rules, variants) are not repeated.
