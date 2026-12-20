# M16 step 1a: why live audio stutters in swb

The report of the first half of the diagnosis that plans M16 (docs/roadmap.md, "M16"), written on
2026-12-03. Base 299bacc plus the tools of this step. Step 1b adds Chromium's numbers (section
"Chromium (step 1b)" at the end).

This is a historical report: the statements about swb ("swb plays the stream at 0.49 to 0.57 of real
time", "the cause", the fixes B to F) describe the base commit 299bacc; the current state is in ADR
0047 ("What holds now (M16)" and the notes of the M16 steps) and docs/devlog.md.

Machine: the development machine (20 cores, idle except for the parallel runs that the text names).
swb: the release build with media (`cargo build --release -p swb --features media`, FFmpeg 9.0.2) plus
debug lines that change no behaviour. Sound: only through the private PipeWire daemon of `swbtools
pw-private` (a null sink, no device; docs/testing.md "Audio output"), no audible sound. Tools and
commands: docs/testing.md "Live streams (M16 step 1a)". Raw numbers and files: the notes file of the
step and `out/m16-s1a/` (local).

## Summary

- **The stutter is reproduced and has one cause.** swb plays the 1.fm stream (and the recording of it,
  served as the station served it) at 0.49 to 0.57 of real time: it plays about 1 s, is silent for about
  1 s, and repeats this every 2 s. In the GUI on the private daemon, 180 s of the local live server give
  **75 silent runs (median 1,005 ms, longest 1,880 ms), 77.6 s of silence in 180.5 s (43 %)**; the media
  time reached 102.0 s after 179.6 s of wall time; 76 `waiting` events. In every run the content goes on
  where it stopped (`content_ms` 0): no jump, no dropped or repeated sample. Headless (silent output,
  real time) gives the same pattern: media time 58.5 s after 119.8 s (rate 0.488), 59 `waiting`. The
  owner hears the same pattern on the live page with built-in speakers (about 1 s of sound, about 1 s of
  silence; 2026-12-03).
- **The cause: the demux thread blocks in the byte source while the audio that it already read waits in
  its backlog and the sample ring (1 s) is empty.** The demux thread reads packets from the demuxer as fast
  as the byte source gives them, as long as the audio backlog is below its bound (4,096 packets or 4 MiB:
  107 s of this stream by packets, 131 s by bytes). The first 33.5 s of the stream come in the first 0.7 s, so the thread reads all of
  them into the backlog in the first second and arrives at the live edge. From then on every `read` waits
  for the next 64 KiB block of the byte source (one block is 2.05 s of audio and arrives every 2 s). While
  the thread waits, **nothing refills the ring**, which holds 1 s: the ring runs dry 1 s after each block,
  the mixer plays silence and the clock stops (`underrun`), the block arrives, the ring refills, and the
  cycle repeats. The log shows it: `the demuxer waited 1753 ms for data (ring 0 ms, backlog 1197 packets
  1000594 B)`: 31 s of audio in the backlog, 0 ms in the ring, the thread waiting for 64 KiB.
- **The proof by experiment** (a one-line change, kept out of the patch, section 6): with the audio
  backlog of an audio-only stream bounded at 64 KiB (2 s), the same runs have **no stall**: the media time
  follows the wall time (rate 1.000 in 120 s headless; 0.9999 in 180 s in the GUI), and the record of the
  null sink has **0 silent runs and 0 jumps**, 356 blocks matched (the gap finder: segments 2, clean). A
  pause of the server of 5 s at 30 s: no stall either.
- **A second defect that the same runs show** (not the cause of the stutter): a stream whose data does not
  come for 10 s while the element needs it **fails with a media error** (`decode error: no progress for
  10000 ms`, `error` event, `pause`). The pause of 40 s at 30 s gives it 10 s after the data ran out
  (with the fix: at 69.5 s; the server resumed at 70 s). Chromium waits (to be measured in step 1b). The
  rule (ADR 0047 section 11) is meant for hostile files, not for a station whose network pauses.
- **Amplifiers, not causes:** the byte source hands out only complete 64 KiB blocks (a read at the live
  edge waits up to 2 s for data that has partly arrived; without the burst the first sound comes after 1.5 s
  and, with the fix, two stalls (1.25 s and 0.75 s) and four short `waiting` events remain in the first
  16 s); the ring holds 1 s only.
- **No cause in:** the resampler (no jump in 180 s of the continuous parts), the mixer's underrun and
  clock rules (they work as designed: silence, clock stopped, content continues), the page thread (headless
  and the GUI give the same numbers; the page does nothing in the audio path), PipeWire's cycle (section 4:
  1024 to 8192 frames change the length of the gaps by no more than the cycle).
- **Not fixed here.** Fixes and their sizes: section 6. The step changes no behaviour of swb.

## 1. The recording

`swbtools live-record https://strm112.1.fm/chilloutlounge_mobile_mp3 --seconds 600` (2026-12-03 08:37,
one recording of three that the step may make; a request with `Range: bytes=0-` and `Accept-Encoding:
identity`). Local only: `fixtures/js/onefm-live/` (git-ignored).

- **Head:** `HTTP/1.0 200 OK`, `Server: DAS`, `Content-Type: audio/mpeg`, `Connection: close`,
  `Cache-Control: no-cache`, `Accept-Ranges: none`, `icy-br: 256` and the other `icy-*` names, `Access-Control-*`
  (origin `*`), `X-Loudness`, a `Set-Cookie` of `DASSessionId` for the domain `strm112.1.fm`, `X-DAS-SessionId`,
  `P3P`. No `Content-Length`, no `icy-metaint`. (The server answers a `Range` request in the same way, as the
  first analysis found.)
- **Stream** (`ffprobe`): MP3, MPEG-1 Layer III, 44,100 Hz, stereo, 256 kbit/s (format bit rate 255,999),
  `start_time` 0; 24,196 packets, 632.04 s of audio in 20,225,378 bytes.
- **Timeline** (1,264 reads of up to 64 KiB, in the order that `recv` returned them): 418,460 bytes by 0.5 s,
  1,073,151 by 1.0 s, 1,105,919 by 1.5 s. **The burst:** the first 1,073,151 bytes (33.5 s of audio) arrive in
  0.73 s, in reads of 16,384 bytes, at about 1.4 MB/s; then 16 KiB reads at 31,928 bytes/s (255.4 kbit/s):
  median interval 0.668 s, 5th percentile 0.002 s, 95th percentile 0.999 s, so the reads come in pairs
  every second. After 60 s the stream is **31.6 s of audio ahead of real time**, and stays so to 600 s
  (30.9 to 31.6 s). 15 gaps of 1.0 to 1.17 s between reads at 427 to 587 s (the network of the recording).

## 2. The tools

`live-record`, `live-serve` (the plan: the recorded burst and timeline, no burst, a slower link, pauses
that shift or catch up, a loop at a frame boundary), `live-headless`, `media-gui live:playing:full:N`,
`audio-gaps` and the levels in the debug log: docs/testing.md "Live streams (M16 step 1a)". The page is the
1.fm page's own sequence: `new Audio(url)`, `volume = 0.8`, `play()` after a click (the 1.fm bundle; the page
listens to no event). The click is the user activation, because swb refuses `play()` without it, as Chromium
(`NotAllowedError`; the first headless run showed it).

## 3. swb headless

Release media binary, `--headless --js`, real time (headless runs the page clock in real time unless
`--virtual-time`; a test of the tool: a 500 ms timer fires at 500 ms of the wall clock). The silent output
consumes the samples at the rate of the page clock, so these runs separate the byte source and the pipeline
from the audio output. 120 s each; the four runs ran in parallel.

| Plan | `ct_rate` (media s per wall s) | media time at the end | stalls ≥ 0.4 s (total) | `waiting` | first `playing` |
|---|---|---|---|---|---|
| burst (recorded) | 0.488 | 58.5 s of 119.8 s | 58 (63.8 s) | 59 | 241 ms |
| no burst (bit rate from the start) | 0.489 | 58.0 s of 118.3 s | 58 (64.0 s) | 59 | 1,536 ms |
| burst, pause 5 s at 30 s | 0.472 | 56.5 s of 119.8 s | 55 (65.3 s) | 57 | 240 ms |
| burst, pause 40 s at 30 s | 0.387 | 15.5 s of 40.0 s, then `error` | 15 | 16 | 241 ms |

- The pattern is the same in all four: the media time stands still for 0.75 to 1.75 s (mostly 1.0 s) every
  2.05 s, with `waiting` and `canplay`, `playing` after each stall: `waiting` at 1,742, 3,496, 5,497, 7,615 ms.
  The stalls are at media times 1.485, 2.485, 3.485 s and so on: after each block the thread gives the ring 1 s
  of audio (its size) and the media time reaches the end of it 1.0 s later.
- `buffered` ends at 32.8 s at 0.75 s (the whole burst was read), then grows by 2.04 s (one block) at each
  arrival, 91.9 s at the end of the burst run: the demux thread is at the live edge, 91 s ahead of the media
  time. `readyState` goes 4, 2, 4. `duration` is `Infinity`, `seekable` has one empty range `[0, 0]`,
  `networkState` 2 (LOADING).
- Without the burst the first sound comes after 1.5 s (the first block needs 64 KiB: 4 sends of 16 KiB); the
  stalls are the same.
- **The pause of 40 s** (the server stops at 30 s, and sends again at 70 s): at 40.4 s (10 s after the data
  stopped) the pipeline fails: `swb_media::pipeline::shared] media pipeline: decode error: no progress for
  10000 ms`, then the events `suspend`, `error`, `pause`. The element had 31 s of audio in its backlog (the
  thread was blocked in the read) and was at media time 15.5 s. The pause of 5 s changes nothing.
- The server's view: the client read everything that was sent (no late send): the byte source keeps the
  connection reading.

With the fix of section 6 (the experiment), the same four runs:

| Plan | `ct_rate` | stalls | `waiting` | first `playing` |
|---|---|---|---|---|
| burst | 1.000 | 0 | 1 (at the start) | 241 ms |
| no burst | 0.983 | 2 (1,250 ms at 2.75 s, 750 ms at 5.0 s) | 7 | 1,536 ms |
| burst, pause 5 s | 1.000 | 0 | 1 | 241 ms |
| burst, pause 40 s | 0.859 | 1 (9.5 s at 60.0 s), then `error` at 69.5 s | 2 | 241 ms |

`buffered` is then 2 to 3 s ahead of the media time (the demux thread's own position). In the pause of 40
s the media time reaches 59.5 s, the end of the 63 s of audio that the server had sent by the pause (the 33.5 s
burst plus 30 s), and the stall begins there; the watchdog fires 10 s later, 0.5 s before the server sends
again. Without the burst 7 `waiting` events remain, all in the first 16 s: the start, two stalls (1.25 s at
2.75 s, 0.75 s at 5.0 s) and four short ones (9.7 to 15.8 s). The lead that the burst gives is not there, and
a read waits for a whole 64 KiB block (2.05 s of audio) while the ring and the backlog hold 3 s.

## 4. swb in the GUI

`swbtools media-gui live:playing:full:SECONDS --audio pw-private` (release media binary, a private Xvfb, the
private daemon, 512 frames per cycle, null sink; the null sink's monitor recorded and compared with the
recording by the gap finder). A click starts the page.

| Run | seconds | silent runs (total, longest) | jumps | `ct_rate` | `waiting` |
|---|---|---|---|---|---|
| local server, burst, swb as built | 180 | 75 (77.6 s, 1,880 ms; median 1,005 ms) | 0 | 0.568 | 76 |
| local server, burst, with the experiment | 180 | 0 | 0 | 0.9999 | 1 |
| **the real stream** (`strm112.1.fm`, network), swb as built | 120 | 53 of 100 ms or more (67.4 s; median 1,005 ms), see below | no reference | 0.490 | 59 |
| **the real 1.fm page** (`--js`, network, a click on its play button), swb as built | 120 | 57 of 100 ms or more (62.3 s, 52 %; median 1,003 ms; longest 2,577 ms) | no reference | not measured (the page is not ours) | 60 `demuxer waited` lines |

The two runs against the real station show the same pattern as the local server: the first gaps are 760 to
770 ms, then 1,005 to 1,120 ms and 1,870 to 1,880 ms (the real page: 769, 1,008, 1,120, 1,867; the local server:
760, 1,005, 1,112, 1,879), then 1.0 s every 2.0 s. The local server reproduces what the real stream does. In the run against the stream
alone the record has one silent run of 12.2 s at 34.3 s that is not in swb's output log (the stream kept
running, `ran 1547 ms`, the page's marks show a stall of 2 s at the most): it ran while four other daemons
started and is the recorder's, not swb's; without it the run has 52 runs and 55.1 s of silence in 120.5 s
(46 %). Records without a reference list every run of exact zeros of 100 ms or more (the stream has
zeros of a few milliseconds between beats: 258 runs of 2 ms or more in the first run, 205 of them
shorter than 100 ms).

**The cycle of the daemon** (1024, 2048, 4096 and 8192 frames, the stream's own `cycle N frames` line
confirms each; 60 s each, the local server with the burst, swb as built, four runs in parallel; the first 60 s
of the run at 512 frames for comparison):

| Cycle (frames) | silent runs | silence | longest | median | `ct_rate` | `waiting` |
|---|---|---|---|---|---|---|
| 512 (first 60 s of the 180 s run) | 29 | 30.9 s | 1,880 ms | 1,005 ms | 0.494 | 30 |
| 1024 | 28 | 29.9 s | 1,901 ms | 1,005 ms | 0.493 | 30 |
| 2048 | 28 | 29.9 s | 1,860 ms | 1,006 ms | 0.493 | 30 |
| 4096 | 28 | 29.9 s | 1,902 ms | 1,047 ms | 0.492 | 30 |
| 8192 | 28 | 30.0 s | 1,899 ms | 1,048 ms | 0.490 | 30 |

A larger cycle changes nothing that matters: the same 28 gaps of about a second, `content_ms` 0 in all of them,
no jump. The null sink reports a delay of 0 at every size (the clock's one-cycle floor, ADR 0047 feature 8,
moves the media time by a cycle at the most: 8192 frames are 171 ms).

The output log of the baseline: the stream runs 1,518 to 1,950 ms between underruns
(`ran 1519 ms, 73216 frames (48200 a second), delay 0 frames, cycle 512 frames`), restarts at each resume
(`streaming 0 ms after the restart`), and the owner's `underrun` and `resumed` lines carry the levels:
`underrun at 1473605 us (ring starved true, ring 0 frames, decoded to Some(1484270) us)`, `resumed at
1473605 us (ring 11494 frames, ...)`. The silence of each run is the wait of the byte source plus the 250 ms
of decoded audio that a resume needs (`RESUME_AHEAD_US`) plus the restart of the stream and its 10 ms
fade-in.

## 5. The candidates

| Candidate | Verdict | Evidence |
|---|---|---|
| **The demux thread blocks in the byte source with audio in its backlog and the ring empty** | **The cause.** | The log line `the demuxer waited N ms for data (ring 0 ms, backlog 1197 packets 1000594 B)` at each underrun (headless and GUI); the experiment that bounds the backlog removes every stall and every silent run (3 plans, 2 modes). |
| The byte source's 64 KiB blocks (a read waits for a whole block) | **Amplifier.** The cause cannot be this alone, as the first analysis saw: the data is 31 s ahead. With the experiment the blocks no longer matter for the burst; without a burst they cost up to 2 s of audio. | Reads wait 1.75 to 2.9 s for the block at the live edge; the blocks are 2.05 s of audio; no-burst plan with the fix: 2 stalls and 4 short `waiting` events. |
| The demuxer and the pipeline on a stream that cannot seek and has no duration (FFmpeg's mp3 demuxer without a seek callback; unknown duration, `ended`, the clock) | **Not a cause.** | `duration` is `Infinity`, `seekable` is one empty range (Chromium's values to be measured: step 1b); the stream opens, plays 120 to 180 s without `ended` or an error; the clock follows the audio. The no-progress limit is a separate defect (section 6, fix C). |
| The resampler (44.1 to 48 kHz) | **Not a cause.** | The gap finder aligns 129 blocks of the baseline record and 356 of the fixed one with the same decoded stream (FFmpeg's own 48 kHz resampling): no jump in any continuous part (tolerance 16 samples); a drift or a gap in the resampler would show as a jump. |
| The mixer's underrun and clock rules (feature 8) | **Not a cause; they make the gap longer.** | `content_ms` 0 at all 75 runs: the mixer played silence, stopped the clock and continued the content; the resume waits for 250 ms decoded and the stream restarts (stops after the ring empties: 0.5 s). |
| The demux thread's waits on the ring | **Not a cause.** | The timed wait (20 to 500 ms) works: with the experiment the ring is at 1,000 ms in every `media levels` line of 120 s. |
| The page thread | **Not a cause.** | Headless (no window, no raster) and the GUI give the same pattern; the page's script is a 250 ms timer; the audio path does not wait for the page thread (M14 feature 8). |
| PipeWire's cycle (512 frames measured) | **Not a cause; no change at 1024 to 8192.** | Cycles of 1024, 2048, 4096 and 8192 frames (section 4): 28 gaps of about 1 s in 60 s at each size, as at 512. |
| The ring (1 s) | **Amplifier.** | A ring of 3 s would hide a 2 s block; it does not remove the cause. |

## 6. Proposed fixes (not implemented)

- **Fix A (the cause).** Bound the audio backlog of a pipeline without a video track by time, not by
  4,096 packets: the demux thread then waits for room in the ring (`DemuxWait::Ring`, which services the
  ring) and does not read the demuxer to the live edge. `crates/media/src/pipeline/demux.rs`, the bound
  of `AudioBacklog::new` (the experiment is one expression, `experiment-backlog.patch` in the notes:
  `64 << 10` for `video_stream.is_none()`); a time bound (about 2 s of packets, so that a high bit rate
  gets as many bytes as it needs) is cleaner than bytes. One file and a test on the fake device (a byte
  source that gives 33 s at once and then a block every 2 s: no underrun). Risk: low; a file with video
  keeps the large backlog (its audio can lie far ahead of its video in the file). Size: small. The
  general form is that a read of the demuxer must not happen while the ring is below a threshold and
  the cache does not hold the bytes: a `ByteSource` method that says whether the next read would block;
  medium, and not needed for the stutter.
- **Fix B (amplifier).** The byte source hands out the bytes of a block as they arrive (a block that is
  still filled is readable up to its fill point), so that a read at the live edge waits for the next
  16 KiB, not for 64 KiB, and the first sound of a stream without a burst comes after the first read (0.1 to
  0.4 s, not 1.5 s). `crates/net/src/media/job.rs`, `cache.rs`, `mod.rs` (`Inner::read`): the cache entry
  is shared and grows, a read returns the part that is there; tests with the live server. Medium; risk
  moderate (the cache's rules about complete blocks: eviction, the end of the file by a short block).
- **Fix C (the pause).** The no-progress limit (ADR 0047 section 11, 10 s) must not fail a stream that
  waits for the network: the element goes on in `waiting` until data or a connection error comes (what
  Chromium does is for step 1b to measure: when it gives up, `stalled`, `error`). `Shared::check_progress`
  and the pipeline's `needs_data` flag: a stream (not seekable, size unknown) whose byte source reports an
  open connection is not a hang. Small to medium; an ADR 0047 update (section 11).
- **Fix D (margin).** A longer sample ring for streams (2 to 3 s; 384 KB per second, per element)
  absorbs the jitter that fix A leaves (a block of 2 s, a pair of reads a second). Tiny
  (`RING_FRAMES`), after fixes A and B decide whether it is needed.
- **Fix E.** `buffered` of a stream shows the demux thread's position (2 to 3 s ahead after fix A, 91 s
  before it), not the data that the byte source holds (34 s ahead with the burst). Step 3 (the element on
  live streams) compares with Chromium's `buffered` (step 1b).

## 7. What step 1b must measure in Chromium

With the tools of this step (the live server, `live-headless`' page; Chromium through the probe tool):

- The same plans in Chromium: the burst, no burst, a pause of 5 s and of 40 s (shifting and catching up),
  a slower link; per plan the events with times (`loadstart`, `loadedmetadata`, `loadeddata`, `canplay`,
  `canplaythrough`, `playing`, `waiting`, `stalled`, `suspend`, `progress`, `error`), `readyState`,
  `networkState`, `currentTime` against the wall clock every 250 ms, `buffered` (the cache or the read
  position?), `duration` (`Infinity`), `seekable`.
- **The time from the click to `playing`** with and without the burst (swb: 241 ms with, 1,536 ms without);
  how much audio Chromium buffers before `canplay` and before `playing` on a stream without the burst.
- **A pause longer than the buffer** (swb gives up after 10 s without data): when does Chromium fire
  `stalled`, `waiting`, `error`; does it reconnect; what `readyState` and `currentTime` do; the end of the
  stream and a closed connection (`ended`? `error`? `networkState`).
- A seek on a live stream (`currentTime = 0`, `= 100`): the result and the events; `seekable`.
- CPU and memory over 5 minutes (swb: not measured here); how much the cache keeps behind the playback
  position.
- What tunein.com's player plays (formats, Icecast ICY or HLS or HTTP progressive; the audio element or
  Web Audio); the budgets.

## 8. Open questions

- Chromium's `buffered`, `duration`, `seekable` and the events on a live stream (step 1b).
- Whether swb should wait for more data before the first `playing` of a stream without a burst (a
  lead), or play at once as it does (Chromium's choice is for step 1b).
- The device's delay on a real card or a Bluetooth sink (the private daemon's null sink reports 0): the
  clock's lag is the delay that PipeWire reports.
- The real station may send ICY metadata when asked (`Icy-MetaData: 1`); swb does not ask, as Chromium
  does not (M16 "Not in M16").
- `Set-Cookie` of the station for another domain is rejected with a `warn!` line (the local server replays
  the recorded head): harmless, and not the cause.

## Chromium (step 1b)

Written on 2026-12-03 for base 97839b4 plus the tools of this step. Chromium 148.0.7778.96 (the
Playwright headless shell, with `--mute-audio`: no sound reaches a device), the local live server of
step 1a with a plain file as the stream (docs/testing.md "Live streams in Chromium"). The cases are in
`tools/probes/live-audio.json`; each ran six times (two sets of three, in parallel; the runs agree, see 9.10); the
raw files and the logs are in `out/m16-s1b/` (local). The owner dropped tunein.com from M16 on
2026-12-03: it was not visited, and live HLS stays out of M16.

### 9.1 Summary

- **Chromium plays a live stream at once and never waits for a lead.** With the burst the first
  `playing` comes 37 to 61 ms after the click (MP3 56 to 61 ms, AAC 37 to 39 ms; `canplaythrough` at 79
  to 82 ms), with 0.3 to 0.9 s of audio in `buffered`. On the recording of the 1.fm stream (the recorded
  timeline: 32 KiB arrive at 0.12 s, 64 KiB at 0.24 s) it is 260 ms, swb's 241 ms. Without a burst the
  first `playing` waits for the first **32 KiB** of the committed MP3 (`loadedmetadata` after 32,768 bytes, not
  after 30,000) and for **64 KiB** of the 1.fm recording (`playing` at 1,555 ms, swb 1,536 ms: the third
  send of 16 KiB), not for a number of seconds of audio.
- **Chromium keeps `buffered` 2.3 s ahead of the media time and reads no further.** `buffered` is one
  range from 0 (the data behind the position stays: it was `[0, 302.0]` at 299.7 s) to the position plus
  2.30 to 2.36 s, at every sample of 5 minutes, also when the server sends 20 s at once or 50 times
  real time. The rest stays in the socket: a sender at 50 times real time blocks after 9.5 MB (the
  kernel's buffers) and then follows the playback. `duration` is `Infinity` and `seekable` is `[0,
  Infinity)` while the stream runs.
- **A pause of the data is a wait, not an error.** The element goes to `waiting` when the media time
  reaches the end of `buffered` (27.3 s after the click in the 40 s pause: the end of the 10 whole 32 KiB blocks
  that had arrived), fires `stalled` 1.1 s later, stays at `readyState` 2 and `networkState` 2 (LOADING) with the
  connection open, and fires no `error`: not in 23 s of waiting in the 40 s pause, not in 75 s of a server
  that sends the head and nothing else (`stalled` at 3.24 s, nothing after). When the data comes, `canplay`
  and `playing` follow at once (0.68 s after the data in the shifted pause, 14 ms after it in the catch-up
  pause) and the position goes on where it stopped: no jump to the live edge.
- **The end by close is `ended`; a reset is a wait with reconnects.** When the server closes the
  connection after the last byte, `durationchange` gives the real duration while 2.3 s of audio remain,
  `ended` follows at the duration. When the server resets the connection Chromium plays the audio that it
  has, goes to `waiting` and `stalled`, and **requests the stream again** with `Range: bytes=OFFSET-` (the
  offset after every byte that it received), again after each reset (0.35 to 0.4 s after it); the station's
  answer (200 from the live edge, as the real one: `Range` is ignored) does not help it, so it stays in
  `waiting` for the last 30 s of the case, with no `error`. The partial 32 KiB block at the reset is lost.
- **Chromium does not stall on the stream of a station without a burst, and stalls on a stream whose
  block is longer than its window.** The 1.fm recording at the bit rate from the start (16 KiB every 0.5 s,
  256 kbit/s: a 32 KiB block is 1.0 s of audio): no stall in 60 s (`ct_rate` 1.000, `buffered` 1.1 to 2.2 s
  ahead). The committed 96 and 64 kbit/s streams at the bit rate (a 32 KiB block is 2.7 and 3.8 s, longer than
  the window of 2.3 s): `waiting` about every 5.5 s (50 to 80 ms; once 2.5 s). A link at half the bit rate
  stalls with a growing lead before `canplay`: 0.47, 0.99, 1.8, 3.16, 3.29 s of audio. swb's stalls at the bit
  rate (step 1a, section 3) are of the same kind, with 64 KiB blocks (2.05 s of the 1.fm stream, 5.5 s of the
  committed MP3) and a ring of 1 s.
- **Stop and play again** (the 1.fm page's `pause()`, `src = ""`, a new `Audio`): the old connection is
  closed by the client at once; `src = ""` fires `abort`, `emptied`, `loadstart` and `error` (code 4) with
  `networkState` 3; the new element plays 33 to 51 ms after `play()`.
- **CPU and memory (5 minutes, the 1.fm recording, muted, three runs): 1.9 to 2.0 % of one core and 420 to
  449 MiB for the whole process tree** (renderer 1.2 %, audio service 0.6 to 0.7 %; the idle page: 0.0 to 0.07
  % and 333 to 336 MiB). The memory grows by 0.09 MiB a second (the data behind the position stays). swb at
  97839b4 (with the stutter): 0.3 % headless, 0.5 to 0.6 % in the GUI, 122 to 124 MiB, +0.06 MiB/s. The proposed
  budgets are in 9.8.
- **The 1.fm page in Chromium** (replay of its fixture with the stream routed to the live server, and one
  live visit): the click shows the spinner (`loadingStation`, a progress bar) until `play()` resolves 270 ms
  later (the replay's interception adds about 230 ms to the start of the request; locally the promise
  resolves after 62 ms), then the stop button. The Socket.IO connection **works in Chromium: a WebSocket**
  (`wss://www.1.fm/socket.io/?EIO=4&transport=websocket`, no polling) that the page opens when the user
  clicks play; it joins the channel and receives the song data (`played_update`: the current song and the
  last nine) for the page's display. swb has no connection (`Connection error: timeout` every 21 s).

### 9.2 The events and the states (the cases `burst`, `burst-aac`, `no-burst*`)

The page is the 1.fm page's sequence (`new Audio(url)`, `volume = 0.8`, `play()` after a click). Times are
ms after the click; the range is the least and the greatest of three runs.

| Case (the stream) | `loadstart` | `loadedmetadata` | `loadeddata` = `canplay` = `playing` | `canplaythrough` | what follows |
|---|---|---|---|---|---|
| `burst`, MP3 96 kbit/s, 20 s burst | 4 to 7 | 33 to 36 | 56 to 61 (`buffered` ends at 0.65, 0.81, 0.86 s) | 79 to 82 (2.27 s) | rs 4, ns 1, one `waiting` at the click only; no stall in 30 s |
| `burst-aac`, AAC 64 kbit/s | 8 to 10 | 36 to 37 | 37 to 39 (0.33, 0.42, 0.49 s) | 80 to 81 (2.32 s) | the same |
| `no-burst`, MP3, 6,000 B at 0, 6,000 B every 0.5 s | 2 to 9 | 2,504 to 2,513 | 2,505 to 2,514 (0.29, 0.39, 0.44 s) | never in 30 s | 4 more `waiting` at 7.9, 13.5, 19.0, 24.5 s |
| `no-burst-aac`, 4,287 B per 0.5 s | 2 to 10 | 3,504 to 3,513 | 3,506 to 3,515 | never | 2 more `waiting` at 7.4 and 18.9 s |
| `no-burst-lead-2s`, 24,000 B at 0, then 6,000 B per 0.5 s | 9 to 11 | 1,012 to 1,014 | 1,013 to 1,016 | never | 4 more `waiting` at 6.4, 12.0, 17.5, 23.0 s |
| the 1.fm recording, no burst (16 KiB at 0, then 16 KiB every 0.51 s; `live-chromium --no-burst`, one run) | 2 | 1,537 | 1,555 (`buffered` 1.1 to 2.2 s ahead later) | never in 60 s | no other `waiting`; `ct_rate` 1.000 |

- The first event after the click is `play`, then `waiting` (`readyState` 0, `networkState` 2), then
  `loadstart`, in the same millisecond. `durationchange` (to `Infinity`) and `loadedmetadata` come together
  (`readyState` 1), `loadeddata`, `canplay` and `playing` together (`readyState` 3), `canplaythrough`,
  `progress` and `suspend` together (`readyState` 4, `networkState` 1).
- `loadedmetadata` waits for data: 36,000 bytes in the MP3 case at 2.5 s (30,000 at 2.0 s are not enough),
  34,296 in the AAC case at 3.5 s (30,009 at 3.0 s are not), 36,000 in the lead case at 1.0 s. The case
  `loadedmetadata-threshold` (a stream that sends N bytes and then nothing, five at once): 30,000 bytes: no
  event, `readyState` 0; 32,768 bytes: `loadedmetadata` at 28 to 29 ms and `loadeddata` and `canplay` 1 ms later
  with `buffered` `[0, 2.2465]`; 33,500, 36,000 and 49,152 the same (three runs). So the first 32 KiB block starts the element. With the 1.fm
  recording the first 32 KiB did not (the recorded stream starts inside a frame; `loadedmetadata` came with
  the 64 KiB at 0.24 s with the burst and at 1.54 s without). After the first event the element plays at once
  with 0.3 to 0.5 s decoded. Chromium does not wait for a lead before the first `playing`.
- Per run the times differ by 1 to 3 ms for the events after the first, by up to 12 ms for the first
  `loadstart`, and by up to 25 ms (one outlier of 60 ms) for the waits. A tolerance of 50 ms is enough for
  the events of a case; the `waiting` and `canplay` times of the stalls of a stream without a lead also
  agree to 30 ms.
- `buffered` after the first `playing`: one range `[0, ct + 2.30 to 2.36]` (3 to 4 `progress` and
  `suspend` events in 30 s: at 82 ms, at 3.2 s with 5.46 s and at 16.9 s with 19.1 s for the MP3; the range
  itself follows the position in steps of the sampling interval). `readyState` 4 and `networkState` 1
  (IDLE) between the `progress` events.

### 9.3 `buffered`, `duration`, `seekable`, and how far ahead Chromium reads

| Value | While the stream runs | After the end by close |
|---|---|---|
| `duration` | `NaN` until `loadedmetadata`, then `Infinity` | the real value (60.003265 s for the 60.03 s file) after `durationchange`, 2.3 s before the end |
| `seekable` | `[0, Infinity)` (one range) | `[0, 0]` (one empty range, as swb's at every time) |
| `buffered` | one range `[0, position + 2.3 s]` | `[0, duration]` |
| `played` | the played range | |
| `networkState` | 2 while the loader waits for data, 1 between reads | 1 |

- `buffered` starts at 0 for the whole 5 minutes (`[0, 302.0]` at 299.7 s): Chromium keeps the data behind
  the position, and a seek back to 0 or into the range works at once (9.6). The tree's memory grows by
  0.085 MiB a second in the 5-minute run (9.8), about 2.7 times the data rate of 32 KB a second.
- It reads 2.3 s ahead and no further. The case `read-ahead-fast` (the stream at 50 times the bit rate, a
  loop): the server's send blocked after **9.5 MB** (9,574,589 bytes, the kernel's socket buffers: `tcp_rmem`
  max 6 MB and `tcp_wmem` max 4 MB on this machine) and was blocked for the last 24.4 s of 40 s, while
  `buffered` stayed 2.29 to 2.35 s ahead. Chromium does not read a burst into its own cache, it leaves it in the
  socket: with the 1.fm recording (31.6 s ahead of real time on the wire) `buffered` was 2.30 to 2.35 s ahead
  for 300 s. A server sees a client that takes the stream at about the bit rate once the kernel's buffers are
  full (the recorded burst of 1 MB fits in them, so `late` stayed empty).
- With `preload` `metadata` or `auto` an element that is not playing reads 2.25 s and then suspends; with
  `none` it makes no request until `play()` (9.6).

### 9.4 Stalls and rebuffering (the cases `no-burst*`, `slow-link`, `pause-*`, `silent-after-head`)

- **Blocks.** Chromium hands the decoder whole blocks of 32 KiB. A stream that stops in the middle of a
  block leaves the partial block unread: in the 40 s pause the server had sent 360,000 bytes (30.0 s) and
  Chromium's `buffered` ended at 27.27 s (the 10 whole blocks, 327,680 bytes = 27.31 s): `waiting` at the media
  time 27.23 s, 27.3 s after the click. In the reset case the
  last 17,556 bytes of 378,004 were lost the same way. (swb's byte source has the same rule with 64 KiB, step
  1a section 5.)
- **Stalls at the bit rate.** The committed MP3 (96 kbit/s) at exactly the playback rate in sends of 0.5 s makes
  `waiting` every 5.5 s (about two blocks of 32 KiB): stalls of 78, 54, 50 ms, then 2,545 ms; `ct_rate` 0.90 to
  0.91 over 25 s. The AAC stream (64 kbit/s) stalls twice in 30 s (`ct_rate` 0.993). With a lead of 2 s at the
  start it is the same (`ct_rate` 0.906). The 1.fm recording (256 kbit/s) at the bit rate does not stall in 60
  s. The reason that fits the numbers: a block of 32 KiB is 1.0 s of the 1.fm stream, less than the window of
  2.3 s that Chromium keeps ahead, but 2.7 s of the MP3 and 3.8 s of the AAC stream, more than the window: the
  window cannot cover the wait for the next whole block below about 114 kbit/s (32 KiB over 2.3 s).
- **The lead before `canplay` grows with each stall.** The link at half the bit rate (`slow-link`) stalls
  five times in 80 s, and the audio ahead of the media time at `canplay` is 0.47, 0.99, 1.80, 3.16 and 3.29
  s; the stalls last 1.8, 2.3, 3.3, 8.3 and 7.8 s. The stream at the bit rate: 0.65, 1.21, 1.89, 3.06 s. The
  first resume needs about half a second, each later one nearly twice the one before, up to about 3.3 s.
- **A pause of 5 s** (shifted or caught up, after 10 s of a 20 s burst): no event at all; the buffer holds.
- **A pause of 40 s** (`pause-40-shift`: the data stops at 10 s and comes again at 50 s; `pause-40-catchup`:
  the 40 s of data arrive at once at 50 s): `waiting` at 27.3 s (`readyState` 2, `networkState` 2), `stalled` at
  28.4 s, the same in all three runs (27.308 to 27.313 s and 28.421 to 28.434 s); `canplay` and `playing` at
  50.677 to 50.682 s (shifted: 0.68 s after the data) and 50.013 to 50.014 s (caught up), the position 27.30 s
  (it was 27.23 s).
  One request in the log: Chromium does not reconnect, and it fires no `error`. `ct_rate` 0.707.
- **A server that never sends a byte after the head** (`silent-after-head`): `stalled` at 3.237 to 3.246 s; no other
  event, `readyState` 0, `networkState` 2, in 75 s: Chromium does not give up in that time.
- `stalled` is 1.11 to 1.17 s after `waiting` in every run of the pause and reset cases.

### 9.5 The end of the stream and a lost connection (`end-by-close`, `close-early`, `lost-connection`)

| Case | Events (ms after the click, three runs) | States at the end |
|---|---|---|
| `end-by-close` (the server closes after the last byte; the 60 s file ends at 10 s of wall time) | `durationchange` at 57,746 to 57,772 (to 60.003265, `buffered` `[0, 60]`), then `pause` and `ended` together at 60,093 to 60,119 | `ended` true, `paused` true, `readyState` 4, position 60.00, `seekable` `[0, 0]` |
| `close-early` (an orderly close at 12 s: 31.48 s of audio) | `durationchange` at 29,246 to 29,263 (31.477551), `pause` and `ended` at 31,593 to 31,610 | the same |
| `lost-connection` (a reset at 12 s) | `waiting` at 30,032 to 30,051 (position 29.93, `buffered` `[0, 29.99]`), `stalled` at 31,196 to 31,205; nothing after, to 60 s | `readyState` 2, `networkState` 2, position 29.93 for the last 30 s, no `error` |

- A lost connection is not the end: the last 1.5 s of data (the partial block, 17,556 bytes) never plays.
  Chromium requests the stream again: four requests in 60 s, the first with `Range: bytes=0-` and the three later
  ones with `Range: bytes=378004-` (the offset after every byte received), at 25.38 s (the first reconnect comes
  late: the media time is then 4.7 s from the end of `buffered`), 37.74 s and 50.14 s (0.35 and 0.40 s after each
  of the server's resets, which came 12 s after each request). The server's answer (200 from the start of its
  stream, as a station answers a `Range` request) is not used; the position does not move.
- The reset needs no special handling in the element: `waiting`, `stalled`, retries.

### 9.6 Seek, stop and play again, volume, preload

- **Seek** (the case `seek`, playing 5 s, `buffered` `[0, 7.26]`): `currentTime = 0` reads back 0 at once and
  gives `seeking`, `waiting`, `seeked`, `canplay`, `playing` within 1 ms, and plays from 0 (2.93 s after 3 s).
  A time inside `buffered` (3.63 s) the same. A time past the end of `buffered` (57.26 s) and 1e6: `seeking`
  and `waiting`, no `seeked`, no new request, the position reads the target and the element stays in
  `readyState` 1 until another seek (`-5` is clamped to 0 and works). `seekable` is `[0, Infinity)`, so no
  `RangeError` or clamp. Nothing throws.
- **Stop and play again** (the case `stop-and-play-again`): `pause()` and `src = ""` give, in 1 ms, `abort`
  `emptied`, `loadstart` and `error` (code 4,
  `MEDIA_ERR_SRC_NOT_SUPPORTED`), `readyState` 0, `networkState` 3 (NO_SOURCE), `paused` true; the server's
  connection ends by the client's close in the same millisecond (`closed_by` `client`). A new
  `Audio(url)` with `play()` gets `playing` 33 to 51 ms later (burst) and a new request with `Range: bytes=0-`;
  it plays the stream from its start (the burst again).
- **`volume` and `muted`** (the case `volume-muted`): the properties read back what was set (`volume` 0.8
  after the page's own set, which fires one `volumechange` at the start); `volumechange` fires for a change
  only (`volume = 0.5`, `muted = true`, `muted = false`, `volume = 0`, `volume = 1`: 5 more events; setting
  `muted = true` or `volume = 0.5` again fires none); `volume = 1.5` and `-0.1` throw `IndexSizeError`, `NaN` throws `TypeError`; playback does not
  change.
- **`preload`** (the cases `preload-none`, `-metadata`, `-auto-before-click`; the element made 6 s before
  the click): `none`: `loadstart` and `suspend` at the creation (`networkState` 1), no request until
  `play()`, then `playing` 32 ms after it. `metadata` and `auto` are the same: a request at the creation,
  `loadedmetadata` at 28 ms, `canplaythrough` at 75 ms with 2.25 s in `buffered`, then no more reading for
  the 6 s (`buffered` stays `[0, 2.2465]`); `play()` then gives `play` and `playing` at once (9 ms) from
  position 0, i.e. **the stale audio of 6 s ago, not the live edge**. (A `new Audio(url)` without `play()`
  loads as `auto`: the 1.fm page's stop makes one.)
- **The 1.fm page's stop** (9.7) creates `new Audio(url)` too, which loads 2.25 s in the background.

### 9.7 The 1.fm page in Chromium

Replay of `fixtures/js/onefm-chilloutlounge` (the stream URL routed to `swbtools live-serve` of the
recording; the page's WebSocket blocked by an init script, see the note below) with `tools/player/player-log.js`.
Steps: click `button[aria-label="Play Chillout Lounge"]`, wait, click `Stop Chillout Lounge`, play again, stop.

| After | The hero button |
|---|---|
| load | `playStation` "Play Chillout Lounge" |
| the click (10 and 110 ms) | `pauseStation loadingStation` "Stop Chillout Lounge" with `<div role="progressbar" aria-busy="true" aria-label="oval-loading">` (the spinner: an SVG with an `animateTransform`, 1 s a turn) |
| 400 ms | `pauseStation show` (no spinner): `play()` resolved 277 ms after the click |
| stop | `playStation` again at once |

The sequence of the media element (page time; the click at 1,737 ms): `create audio` (the constructor with the
URL), `volume = 1` (the page's slider), `play()`, then `play`, `waiting`, `loadstart` (+11 ms), `loadedmetadata`
(+252 ms: the replay's interception), `loadeddata`, `canplay`, `playing` (+277 ms; the promise settles),
`suspend` and `canplaythrough` (+375 ms, 2.38 s buffered), `suspend` at 0.73 s. **Stop**: `pause()`, `src = ""`,
and within 1 ms a **new** `Audio(url)` with `volume` that loads as `auto` without `play()`: `loadstart`,
`loadedmetadata`, `canplaythrough` with 2.25 s after 240 ms (the page's effect makes an element whenever the
station's URL is set). **Play again**: `pause()`, `src = ""` on that element, a third `Audio(url)`, `play()`;
`playing` 247 ms after the click. Each old element fires `abort`, `emptied`, `loadstart`, `error` after
`src = ""`; the page listens to no media event.

- **Socket.IO** (one live visit, muted, 45 s on the page, a click, 40 s of play; `out/m16-s1b/1fm-live-visit.json`):
  the page makes **no Socket.IO request before the click**; after the click at 46.76 s it opens one
  WebSocket, `wss://www.1.fm/socket.io/?EIO=4&transport=websocket` at 47.28 s (`upgrades: []`, ping interval
  25 s, ping timeout 20 s), receives the open packet, sends `40`, receives `40{"sid":...}`, sends `42["join","chilloutlounge"]` and gets
  `joined` and `played_update` (`currently_playing` {artist, title, album, year, timestamp} and `last_played` with 9
  songs): the console shows `[Socket.IO] Connecting`, `Connected!`, `Joining channel: chilloutlounge`, `Joined channel`,
  `Song update received` and `Song reaches the listener in 0.0s`. **It is for the "now playing" display**: the
  page's script (`index-*.js`, a component of the player) sets the artist and title that it shows from
  `played_update`, after the delay that the stream's lead gives (`Song reaches the listener in 120.0s` in the replay
  run); the audio does not depend on it. The client is `io({transports: ["websocket", "polling"], reconnection: true,
  reconnectionAttempts: 10, reconnectionDelay: 1000})`. The ping at 72.45 s was answered. The page also fetches
  `https://www.1.fm/api/playhistory/chilloutlounge` every 30 s (at 1.9, 32.1, 62.2 s). The console had no error
  in 87 s (only React Router's two warnings).
- With the WebSocket blocked (an init script that throws from `new WebSocket`) and no network (the polling
  requests are not in the fixture) the replay's console shows `[Socket.IO] Connecting` and `Cleaning up` in turns
  and no `Connection error`. swb's `Connection error: timeout` every 21 s therefore comes from swb's side:
  `new WebSocket` is missing or fails, and the polling fallback does not connect either (not investigated).
- **The stream request** (live visit): `GET https://strm112.1.fm/chilloutlounge_mobile_mp3?aw_0_req.gdpr=true`,
  `Range: bytes=0-`, 0.28 s after the click; answered `200`, `audio/mpeg`, `Server: DAS`, `icy-name`, `icy-br: 256`, `icy-url`,
  `icy-description`, `icy-genre`, `icy-pub`. Chromium sent no `Icy-MetaData` header. `playing` 729 ms after `play()`, `canplaythrough` at
  839 ms (2.377 s), `buffered` `[0, 30.72]` at 28.4 s of play.

Note on the network: the replay tool does not see WebSockets (the CDP `Fetch` domain pauses HTTP requests only), so the
first four replay runs (two to find the button, two with the stream route) reached the real Socket.IO server of 1.fm
(`Connected!` in their console): four short WebSocket sessions of the page, no stream, besides the one live visit that
the brief allowed. The later replay runs had the WebSocket blocked.

### 9.8 Budgets (works items 3 and 5)

Method. The 1.fm recording (`fixtures/js/onefm-live`, 256 kbit/s, 10 minutes) is served by the live server with its
recorded burst; the page is the 1.fm page's sequence (`live_audio.page_html`: `new Audio`, `volume`, `play()` after
a click); every run lasts 300 s after the click. Chromium: `swbtools live-chromium` (muted headless shell, a
viewport of 400 x 200, the whole process tree: browser, renderer, GPU, network service and audio service;
`SystemInfo.getProcessInfo` CPU time and `/proc/PID/status` `VmRSS` every 5 s). swb: the release media build of
97839b4 (`cargo build --release -p swb --features media`, FFmpeg 9.0.2), `live-headless` (silent
output, no window) and `media-gui live:playing:full:300 --audio pw-private` (a private Xvfb and the private
PipeWire daemon's null sink: no sound; the process `swb` sampled every 5 s with `procsample.ProcessSampler`).
CPU is a share of one core (100 is one core) from 15 s after the click to the end (285 s); memory is `VmRSS` of the
process (tree). Three runs each (swb's GUI: three). What else ran on the machine: the other session's builds and GUI
runs with sound, the owner's services (load average 3 to 8 on 20 cores); each tree was measured alone (not the
machine).

| Measure | Chromium (3 runs) | swb at 97839b4, headless (3 runs) | swb at 97839b4, GUI (3 runs) |
|---|---|---|---|
| click to first `playing`, with the recorded burst | 260, 267, 260 ms | 251, 241, 240 ms | 242, 244, 242 ms |
| click to first `playing`, no burst (`--no-burst`) | 1,555 ms (1 run) | 1,536 ms (step 1a, 1 run) | not measured |
| CPU over 285 s | 1.95, 1.88, 1.99 % (renderer 1.17 to 1.25, audio service 0.60 to 0.68, browser 0.07 to 0.08, network 0.02, GPU 0.00); the idle page 0.00 to 0.07 % | 0.33, 0.26, 0.27 % (`swb-media-demux` 0.15 to 0.18, `page` 0.09 to 0.14) | 0.49, 0.55, 0.56 % (`data-loop` 0.20 to 0.23, `swb-media-demux` 0.14 to 0.15, `swb` 0.13 to 0.15) |
| memory: the page before the click | 333 to 336 MiB (tree) | not measured | 80, 80, 81 MiB (the process at the click) |
| memory 15 s after the click | 420, 422, 421 MiB | 86, 85, 84 MiB | 105, 105, 108 MiB |
| memory at 300 s (above the page before the click) | 444, 449, 447 MiB (+111 to +113) | 110, 109, 110 MiB | 124, 122, 124 MiB (+41 to +44) |
| growth of memory in 285 s | 0.086, 0.095, 0.093 MiB/s | 0.087, 0.083, 0.093 MiB/s | 0.066, 0.058, 0.059 MiB/s |
| media time against wall time (`ct_rate`), stalls of 400 ms or more | 1.0000, 1.0000, 1.0000; none | 0.737, 0.738, 0.738; 74 to 75 | 0.737 in all; 72; the record has 78 to 94 silent runs of 100 ms or more (78.5 s) |
| `buffered` ahead of the media time | 2.30 to 2.35 s at every sample | 12 to 108 s | 3.9 to 108 s |

- **Chromium's tree costs 1.9 to 2.0 % of a core and grows by 0.09 MiB a second** (a hypothesis, not measured:
  the data behind the position stays, as `buffered` starts at 0 after 300 s; most of the +111 MiB comes in the
  first 15 s, 342 to 420 MiB). Its idle page costs 333 MiB (the headless shell's GPU process with its software
  renderer is 105 MiB of it). The tree's memory is the sum of `VmRSS` of its processes, so pages that they share
  count more than once: it is not comparable with the one process of swb. Chromium ran with `--mute-audio`,
  which may lower the CPU of its audio service.
- **swb costs 0.3 % headless and about 0.5 % in the GUI, and its memory grows at the same 0.06 to 0.09 MiB a
  second.** The server sent 10.1 MiB in 300 s (0.034 MiB/s); what else grows (the byte source's cache, the
  packets of the demux backlog, the decoder's state) was not measured. Both numbers are low because the
  pipeline stands still for about a quarter of the time (the stutter: 74 stalls): **measure again after step
  2**; the decode work then rises by about 1.35 times.
- Chromium keeps the data behind the position, so its growth is no reference for works item 5 (one hour, memory
  bounded). Its cap is not known (a run of one hour was not made).

**Proposed budgets** (M14's method: what swb reaches (the worst of three) plus 25 % rounded up to 5 ms or 10
MiB, a floor of 1 % of a core for the CPU of a stream that plays; start times as in `docs/media-diagnosis.md`
section 6 and `docs/performance.md` "M14 exit"; to be measured again at step 4 on the fixed code):

| Budget | Limit | swb now | Chromium |
|---|---|---|---|
| click to first `playing`, the recorded burst, `live-headless` and the GUI | **at most 315 ms** | 251 ms | 267 ms |
| click to first `playing`, no burst (the recording with `--no-burst`) | **at most 1,920 ms** (fix B can lower it to 0.5 s) | 1,536 ms | 1,555 ms |
| click to first `playing`, the committed test streams with the burst | not set: one swb run (51 ms) and 4 ms above Chromium's worst; set at step 4 from three runs | 51 ms | 37 to 61 ms |
| CPU of the swb process over 285 s of a live stream, GUI | **at most 1.0 %** of a core (the floor: swb's worst 0.56 % plus 25 % is 0.70 %; measured again after step 2) | 0.56 % | 1.99 % |
| memory of the swb process above the page before the click, at 300 s and (works item 5) after one hour | **at most 60 MiB**, flat after the first 10 minutes (growth at most 0.01 MiB/s) | +44 MiB, 0.06 MiB/s | +113 MiB, 0.09 MiB/s |
| media time follows the wall time over 300 s | `ct_rate` at least 0.999 and no stall of 400 ms or more with the burst | 0.737 and 72 stalls | 1.000 and none |
| `buffered` ahead of the media time | 1 to 4 s after step 2a | 3.9 to 108 s | 2.30 to 2.35 s |

The 1.0 % and the 60 MiB are limits for swb's own process; Chromium's numbers are for the whole tree of a headless
shell (swb's window and its audio thread are in the process).

### 9.9 Answers to sections 7 and 8

Section 7 (what step 1b must measure):

1. **The same plans in Chromium.** 9.2 to 9.5 and 9.10: the burst, no burst (three variants), pauses of 5 s
   and 40 s (shifted and caught up), the link at 0.5, the end by close, a close at 12 s, a reset at 12 s and
   a server without a body, with the events and the states.
2. **From the click to `playing`.** With the burst: 37 to 61 ms (the 20 s burst of the test streams) and
   260 ms on the recording of the 1.fm stream (its first 32 KiB arrive at 0.12 s, 64 KiB at 0.24 s); swb
   240 to 251 ms on the recording (9.8). Without the burst: 1,555 ms on the recording (swb 1,536 ms: both wait for
   the third send of 16 KiB, 64 KiB), 2.5 s for the committed MP3 and 3.5 s for the AAC stream (6,000 and
   4,287 bytes every 0.5 s), 1.0 s when 2 s of audio come at once. Chromium does **not** wait for a lead: it needs
   the first 32 KiB (30,000 bytes: nothing; 32,768: `loadedmetadata` at 28 to 29 ms and `canplay` at 29 to 30 ms, in the
   case `loadedmetadata-threshold`) and then plays with 0.4 to 0.5 s decoded and `readyState` 3. After a
   stall it waits for a lead that grows from 0.5 to 3.3 s (9.4).
3. **A pause longer than the buffered audio.** `waiting` when the media time reaches the end of the whole
   32 KiB blocks (27.3 s in the 40 s pause), `stalled` 1.1 s later, `readyState` 2, `networkState` 2, the
   position still, no `error` (23 s of wait in the 40 s pause, 75 s without any byte), no reconnect while the
   connection is open; when the data comes `canplay` and `playing` fire and the position goes on from where it
   stopped (9.4).
4. **The end of the stream and a lost connection.** The end by close: `durationchange` (the real duration),
   then `pause` and `ended` at the duration; `networkState` 1. A reset: `waiting` and `stalled`, `readyState` 2,
   `networkState` 2, reconnects with `Range: bytes=OFFSET-` (0.35 to 0.4 s after each reset), no `error`
   in 36 s (9.5).
5. **What `buffered` reports.** One range `[0, position + 2.3 s]` from 0, growing with the position: the data in
   whole 32 KiB blocks that Chromium took from the connection, not the data that the server sent (34 s ahead with
   the recording) and not the data behind a lost connection. `duration` `Infinity`, `seekable` `[0, Infinity)`
   (9.3).
6. **A seek.** `currentTime = 0` or into `buffered` works at once (the data behind the position stays); past the end
   of `buffered`, `seeking` stays without `seeked` and without a request; `-5` clamps to 0 (9.6).
7. **How far ahead Chromium reads.** 2.3 s; the rest of a faster stream waits in the socket. A sender at 50 times
   real time blocked after 9.5 MB; with the recorded burst `late` stayed empty, because the burst fits in the
   buffers of the kernel (9.3).
8. **CPU and memory over 5 minutes:** 9.8. The cache behind the position: Chromium keeps it (`buffered` starts at
   0 after 300 s) and its tree grows by 0.085 MiB a second.
9. **tunein.com:** not measured (owner, 2026-12-03). The forms of live stream that Chromium plays are the same
   whatever the site: an HTTP stream without a length, with or without `icy-*` headers (Chromium sends no
   `Icy-MetaData`), MP3 or AAC in ADTS (the cases `burst`, `burst-aac`).

Section 8 (open questions):

- Chromium's `buffered`, `duration`, `seekable` and the events: 9.2, 9.3.
- A lead before the first `playing`: Chromium has none. swb plays at once with the burst (251 ms) and need not
  wait; without the burst the wait of 64 KiB is the amplifier of fix B (9.11).
- The device's delay: not a Chromium question; not measured.
- ICY metadata: Chromium's request to the 1.fm station has no `Icy-MetaData` header (live visit, 9.7): swb does not
  ask either.
- The station's `Set-Cookie`: not tested in Chromium (the local server replays no cookie in the test streams).

### 9.10 Run to run, and the tolerances

- The 22 cases ran six times, in two sets of three parallel processes (17 minutes each; the second set with the
  committed page script, the first with an earlier one that set `volume` before the source, so that it had no
  `volumechange` at the start: `new Audio(url)` and then `volume = 0.8` is the 1.fm order and fires one at +2 to
  +9 ms). In all six runs of every case the events come in the same order with the same `readyState`,
  `networkState`, `duration`, `seekable` and `buffered` at each event. The times of one event differ by 1 to
  5 ms between the runs for the cases with the burst and by 10 to 32 ms (the largest: 32 ms, `no-burst-aac`) for the
  cases with a stall or a wait; `ct_rate` differs by 0.0001 to 0.0021. `buffered` ahead is 2.28 to 2.37 s in every
  sample of every case that plays. A comparison with swb needs a tolerance of **50 ms** for the times of the
  events and **0.05 s** for `buffered` ahead.
- Values that vary between the runs by design: the server's `seconds` and `at`.
- The runs shared the machine with the other work of the session (builds, tests, the GUI runs of step 2a with
  sound, the owner's services; load average 3 to 8 on 20 cores); no case shows a disturbance.

### 9.11 What the numbers say for the next steps

**swb and Chromium on the same streams** (swb: `live-headless` on `fixtures/media/live-mp3.mp3`, release media
build of 97839b4, silent output, real time, one run each; Chromium: the probe cases; `out/m16-s1b/swb-cases/`):

| Case | Chromium | swb at 97839b4 |
|---|---|---|
| `burst` (96 kbit/s, 20 s burst, 30 s) | `playing` at 53 ms, no stall, `ct_rate` 1.000, `buffered` 2.3 s ahead | `playing` at 51 ms, **6 stalls of 0.9 to 4.4 s** (24 s in 30 s), `ct_rate` 0.21, `buffered` 43 s ahead at 30 s: the cause of step 1a, much stronger here because a 64 KiB block is 5.46 s of this stream |
| a close after 12 s (`close-early`) | `durationchange` (31.48), then `pause` and `ended` at 31.6 s | `pause` and `ended` at 40.4 s (the stalls), `duration` stays `Infinity` |
| a reset after 12 s (`lost-connection`) | `waiting` and `stalled` at the end of the whole blocks, reconnects with `Range`, no end, no `error` | `ended` at 40.4 s as for a close: the byte source takes a reset for the end; no `stalled` |
| the end by close (`end-by-close`) | `durationchange` to 60.003265, `ended` at 60.1 s | `ended` at 62.6 s, `duration` `Infinity`, `seekable` `[0, 0]` |
| no byte after the head (`silent-after-head`) | `stalled` at 3.24 s; no `error` in 75 s | **`error` and `pause` at 10.0 s** (`readyState` 0, `networkState` 3): the no-progress limit |

The 1.fm recording at 256 kbit/s (block of 2.05 s) hid the effect of the block size less than it shows here; the
exit test must run the committed 96 kbit/s MP3 and the AAC stream as well as the recording.

**Step 2a** (the audio backlog by time; in another session, not touched here): Chromium's own window is 2.3 s of
`buffered` ahead of the position. A bound of about 2 s of packets (the plan of 2a) gives swb a `buffered` of the
same size, which is also what 9.3 asks of step 3 (Fix E). Add the committed 96 kbit/s stream to its test: it
stalls 4.4 s at a time today.

**Step 2b** (the no-progress limit, ADR 0047 section 11). The rule of Chromium: an element that waits for data
whose connection is open stays in `waiting` (`readyState` 2 with data behind it, 0 or 1 without) and
`networkState` 2, fires `stalled` about 1.1 s after `waiting` (3.24 s after the request when the stream never
starts), and fires **no `error` for lack of data**: not in 23 s of wait with data behind the position, not in 75 s
without any byte. The limit for hostile files (a decoder that does not advance) stays for what it was made for:
the limit applies when the byte source is *not* waiting for a connection that is open (a stalled demuxer on bytes
that it has). A byte source that is waiting is not a hang. The reset: Chromium reconnects (with `Range:
bytes=OFFSET-`); swb may do the same or not (the station answers 200 and the stream restarts at the live edge,
which Chromium does not use). Keep `waiting` and `stalled` and no `error`; the `ended` of swb for a reset is wrong
(9.5). `stalled` is new for swb: swb fired none in the cases above.

**Step 2c** (the byte source). Chromium's block is 32 KiB (the stream starts at the first 32 KiB, the last partial
block of a stalled stream is not delivered) and it stalls on a stream at exactly the bit rate every two blocks;
the owner's page has the burst. So **2c is not needed for parity**: with 32 KiB blocks swb would equal Chromium; with
the bytes of a block as they arrive it would be better than Chromium. 2c stays "if the gap check needs it"; the
check for a stream without a burst must compare with Chromium's stalls, not with none (works item 2, below). A
ring of 1 s (Fix D) needs no change for Chromium's behaviour (Chromium's window is 2.3 s ahead).

**Step 3** (the element on live streams), the departures that the cases show, in the order of the page's use:

1. `seekable`: `[0, Infinity)` in Chromium while the stream runs, `[0, 0]` in swb; `[0, 0]` in both after the end.
   The 1.fm page never reads it; the seeks of 9.6 need the data behind the position (Chromium keeps it).
2. `buffered`: `[0, position + 2.3 s]` (swb before 2a: 91 s ahead; after 2a 2 to 3 s: equal in kind).
3. The end: `durationchange` to the real duration, then `pause` and `ended` (swb: `ended` with `duration` `Infinity`).
4. `stalled` 1.1 s after `waiting`; no `error`; a reset is no end (2b).
5. The first events: `play`, `waiting`, `loadstart` in one task, `volumechange` at +2 ms when `volume` is set
   after `new Audio(url)` (the 1.fm order), `loadedmetadata` with `durationchange`, `loadeddata`, `canplay` and
   `playing` together (swb: the same, at 51 ms on the test stream), `canplaythrough` 25 to 45 ms later (swb: at
   the same time as `playing`).
6. `src = ""` after `pause()`: `abort`, `emptied`, `loadstart`, `error` (code 4), `networkState` 3, `readyState` 0, the
   connection closed at once.
7. `preload`: a `new Audio(url)` that is not played reads 2.25 s and suspends (the 1.fm page makes one at
   every stop); `play()` then starts at once from position 0 (stale audio). swb's byte source reads up to
   15 MiB ahead of a reader: for a live stream it must not hold that for an element that does not play.
8. `volume`, `muted`: Chromium's rules above (9.6) are those of the M14 probes; no new departure expected.
9. **The page's Socket.IO** (works item 9): the 1.fm page opens `wss://www.1.fm/socket.io/` after the click and
   shows the artist and title from it (9.7); its client allows `websocket` and `polling`. swb has no `WebSocket`
   for pages (only the automation server has a WebSocket server), so the page logs `Connection error: timeout`
   every 21 s and its polling does not connect either (why: not investigated). First find out why the polling
   fails (it is the smaller fix: XHR long polls); a `WebSocket` client (RFC 6455, TLS, the API with its events and
   `binaryType`, limits) is a feature of its own with an ADR. Decide at step 3: fix the polling, build the
   WebSocket, or list the page's error as a known departure (the audio does not depend on it).

**The works list (`docs/milestone-records.md`, M16), proposed changes:**

- Item 2: "the same for a stream without the burst" can stay "no gap" for the recording: Chromium does not stall on
  it in 60 s. For the committed 96 and 64 kbit/s streams at the bit rate Chromium stalls (a 32 KiB block is longer
  than its window of 2.3 s: every 5.5 s for the MP3, twice in 30 s for the AAC stream); there the clause is "no
  more stalls and no longer total stall than Chromium on the same plan". "Through a network pause of 5 s":
  Chromium has no event at all in it (the 20 s burst covers it), as the list says.
- Item 3: the time from the click to the first `playing`: **at most 315 ms with the burst** (Chromium 260 to 267
  ms on the recording, swb 240 to 251 ms) and at most 1,920 ms without it (Chromium 1,555 ms, swb 1,536 ms; 9.8).
- Item 4: as written, with Chromium's events: `waiting`, then `stalled` about 1 s later, `playing` when the data
  comes, the position goes on where it stopped; a lost connection (reset) the same, never `ended`; the end by
  close is `durationchange` and `ended`.
- Item 5: Chromium **keeps** the data behind the position (`buffered` starts at 0, 0.085 MiB a second in 5
  minutes); swb's requirement ("the cache behind the playback position goes") is stricter than Chromium's. Keep it
  and measure one hour in swb (Chromium's cap is not known: not measured).
- Item 6: the members of 9.3 and the cases of 9.2 to 9.6 are the probe cases to run against swb (the file
  `tools/probes/live-audio.json`, `--with-swb`) with `DEPARTURES` for what is left.
- Item 7: MP3 and AAC (ADTS) in the forms of Icecast and Shoutcast: Chromium plays both (`burst`, `burst-aac`) from
  `HTTP/1.0 200` streams without a length; no `Icy-MetaData` request. tunein.com is out of scope (owner), so no
  other forms are known; **live HLS is not needed** for the owner's sites that were named.
- Item 9: the Socket.IO decision above (the polling fallback, a `WebSocket`, or a listed departure).
- New: the committed streams (`fixtures/media/live-mp3.mp3`, `live-aac.aac`) and the live server's file mode are
  the inputs of the swb tests of steps 2 and 3 (a test that serves them through `swb-net`'s test server with a
  burst, no burst and a pause).

### 9.12 The stream forms of Icecast and Shoutcast servers (step 3b2)

**Method.** 38 probe cases (`tools/probes/live-forms.json`) on the committed test streams, each in the forms below,
run three times in Chromium (the headless shell, `--mute-audio`, no sound; the events are the same in the three
runs, the times of `playing` differ by 0 to 23 ms); the answers are committed in `tools/probes/live-forms-chromium.json`.
`swbtools live-cases` runs them on swb. `length-54m-ranges-mp3` was added after the first runs, and
`chunked-mp3-end`, `chunked-mp3-lost` and `length-54m-mp3-end` first ran 30 s, too short to see the end, so these four
have runs of their own. The forms are made up from the descriptions of the servers (the 1.fm answer of step 1a
for `http10`, the Shoutcast v1 and Icecast 2.4 header sets, chunked and close-delimited HTTP/1.1); the values are
not from a recording. The head lines that end in `\n` only (`icy-lf`) are a test of the reader: no source that I can
name says that a Shoutcast server sends them.

**Chromium plays every form as the plain stream** (`HTTP/1.0 200`, no length), with the same events in the same
order (`volumechange`, `play`, `waiting`, `loadstart`, `durationchange`, `loadedmetadata`, `loadeddata`, `canplay`,
`playing`, `canplaythrough`), `readyState` 4, `networkState` 1, `duration` `Infinity`, `seekable` `[0, Infinity)`,
`buffered` 2.3 s ahead, rate 1.000, no stall, one request with `Range: bytes=0-`:

| Form | Result in Chromium |
|---|---|
| `ICY 200 OK` (`icy-mp3`, `icy-aac`, `icy-lf-mp3`) | plays; `loadeddata` and `playing` at 59 to 80 ms for MP3 (the other forms: 33 to 49 ms), 38 to 46 ms for AAC; `progress` and `suspend` at 104 ms |
| `ICY`, no burst (`icy-mp3-no-burst`) | first data at **5,013 ms** (64 KiB); no stall in 20 s (the plain stream: 2,507 ms, then a stall every 5.5 s) |
| Icecast 2 headers (`icecast2-mp3`, `-aac`) | the plain stream, `playing` at 38 to 39 ms |
| `HTTP/1.1` chunked (`chunked-mp3`, `-aac`), close-delimited `HTTP/1.1` (`close11-*`) | the plain stream, `playing` at 36 to 40 ms |
| chunked, no burst | first data at 2,512 ms, then three more `waiting` (as the plain stream) |
| chunked, the server ends it (the chunk of size 0) | `durationchange` (60.003 s) at 57.8 s, `pause` and `ended` at 60.14 s (as `end-by-close`) |
| chunked, a reset at 12 s | `waiting` at 30.0 s, `stalled` at 31.2 s; no `ended`, no `error`; asks again with `Range: bytes=378004-` three times (answered 200 from byte 0 and reset again) and a fourth time |
| content type `audio/mp3`, `application/octet-stream`, none, `text/html` (MP3 data); `audio/aacp`, `audio/x-aac`, `application/octet-stream`, none, `text/html`, `audio/mpeg` (AAC data); `audio/aac` (MP3 data) | the plain stream: the type is not used |
| 301 or 302 from a "listen" URL to the stream, same origin or another port of 127.0.0.1 | follows; the server sees `listen.mp3` and then `live.mp3`, each with `Range: bytes=0-`; the plain stream, `playing` at 33 to 43 ms |
| `Content-Length: 2147483647` or `54000000` (`Accept-Ranges: none`) | plays at rate 1.000 with one request; **`duration` is finite**, the length over the bit rate: 178,956.97 s (96 kbit/s MP3), 4,500 s, 6,650.66 s (the AAC stream at 54,000,000: its rate as FFmpeg measures it); `seekable` `[0, 0]`; `readyState` 4 and `networkState` 2 at the first data; `progress` with each read (55 in 20 s), no `suspend`; `buffered` 2.3 s ahead |
| the same, the server closes at the end of the file (rate 4, `length-54m-mp3-end`) | `waiting` at 57.4 s, `stalled` at 58.6 s; no `error`, no `ended`; 7 requests, `Range: bytes=720353-` six times, answered 200 from byte 0; `buffered` up to 49.9 s ahead of the position (it uses the answers) |
| `Accept-Ranges: bytes`, no length | the plain stream (`seekable` `[0, Infinity)`); a seek to 1 s inside `buffered` plays on, a seek past it waits; still one request |
| `Accept-Ranges: bytes` with the real length (720,353) | opens with one request; `duration` 60.029 s, `seekable` `[0, 60.029]`, `networkState` 2; it reads the whole burst (`buffered` 19.6 to 19.8 s ahead, as for a file) |
| `Accept-Ranges: bytes` with 54,000,000 | opens with one request; `duration` 4,500 s, `seekable` `[0, 4,500]`, `buffered` 2.3 s ahead |

`canPlayType` in Chromium (and swb): `audio/mpeg`, `audio/mp3`, `audio/aac` `probably`; `audio/aacp`, `audio/x-aac`,
`application/octet-stream`, `text/html` and `audio/aac; codecs="mp4a.40.2"` `""`; so a `<source type="audio/aacp">` is
skipped by both. (`audio/x-mpegurl`: Chromium `maybe`, swb `""`; HLS, not in M16.)

**swb at 7404e8b**: 23 of the 38 cases agree. The four `ICY` cases **fail**: `ureq` rejects the status line, the
element gets a media error (code 4) and `play()` rejects with `NotSupportedError`. Two cases do not open in 20 s (the
claims of ranges with a length: the MP3 demuxer's probe of the last 128 bytes made the byte source read the paced
stream to its end, see ADR 0047 notes of step 3b2; fixed in its fix round). The rest play with the differences listed in `live_compare.DEPARTURES`: the finite
duration of a length that is a lie, the start without a burst, the end and the reset of a chunked stream.

**swb after step 3b2**: the `ICY` cases play (`swb-net`, `network/icy.rs`); all 61 cases of both files pass with the
listed departures (the 23 of step 3a unchanged). What stays different: the duration of a stream with a length (swb:
`Infinity`), no reconnect after a cut, Chromium's slower start of an ICY MP3 stream and its 64 KiB for the first
data of an ICY stream without a burst. The claims of ranges with a length open (one request) after the fix round:
the demuxer's seek to the last 128 bytes fails at once (the byte source: a seek that a paced body that ignores
`Range` cannot reach in 10 s), after a sample of 2 s of the server's rate, so swb opens at 2.0 s (Chromium 36 to
39 ms) with 21.5 s in `buffered` (Chromium 3.0 s).
