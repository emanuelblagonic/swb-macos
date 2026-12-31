# ADR 0048: Media Source Extensions

- Status: accepted
- Date: 2026-11-30

## Context

M15 (roadmap, "M15: The videojs.org player") makes the player of
videojs.org work. Its hls.js 1.7.4 plays Mux's HLS stream (H.264 and AAC in
fragmented MP4, 7 video and 3 audio renditions, 9 segments of 4 s) over
Media Source Extensions (MSE). The owner decided (ground rules, 2026-11-20
and 2026-11-30): FFmpeg demuxes and decodes; swb writes MSE with the
segment boundaries of its byte stream formats, the media clock and the
synchronization; dedicated workers, `MediaSourceHandle`, WebM in MSE and
native HLS are not in M15.

Step 1 ([player-diagnosis.md](../player-diagnosis.md)) measured what the
page does in Chromium 148 (sections 3 and 4), the APIs behind it (section 9,
the probe files `tools/probes/mse-*.json`, `vtt-tracks.json`,
`fullscreen-api.json`) and the open questions (sections 8 and 9.11). Its
results are the input of this ADR; the section numbers below that start
with "diagnosis" point there.

What exists (base 2e1b710): the media element and the pipeline of ADR 0047.
The pipeline reads a byte source on a demux thread (FFmpeg's demuxer
through custom I/O, section 5), decodes audio there, decodes and converts
video on a video thread, and reports to the element in the engine
(`engine/src/media/`), which fires the events as media element tasks. The
C boundary (`swb-media-ffi`) opens decoders only from a demuxer's stream
(`swb_decoder_open`). The Blob URL store is in the binding state of
`swb-web` (`file_api`, `BlobUrls`). The engine's media state answers a
script's read of any member with one `MediaInfo` record
(`EngineHost::media_state`).

**The spikes.** This ADR was written with spikes that are not committed (the
patch and the commands are in the notes of the step). A Rust example in
`swb-media-ffi` reads the ISO BMFF byte stream itself (option A, below), and
two new C functions open a decoder from codec configuration bytes and make a
packet from bytes. Release build, one thread, the development machine (20
cores, load average about 5 from other work); FFmpeg 9.0.2 in-process,
`ffprobe` 7.1.5 of the system for the comparison.

1. **Who reads the `moof`** (on the 90 media segments of the 10 renditions
   of `fixtures/js/videojs-player`, with their 8 distinct init segments, and
   the 28 test segments of `fixtures/media/mse/`; 12,245 frames):
   - **A, swb's reader** (top-level box scan; `moov`, `trak`, `tkhd`,
     `mdhd`, `hdlr`, `stsd` with `avc1`/`avcC` and `mp4a`/`esds`, `mvex`,
     `trex`; `moof`, `traf`, `tfhd`, `tfdt`, `trun`): decode time stamp,
     size and key flag equal `ffprobe -show_packets` for every frame;
     durations equal wherever `ffprobe` gives one (it gives none for Mux's
     video packets) except the last audio frame of two test segments
     (`trun` says 512 samples, FFmpeg 1024). Presentation times equal
     FFmpeg's for all test segments and Mux's audio. For Mux's video
     FFmpeg adds a constant to every presentation time: 767, 850, 1500,
     1406 and 1318 ticks of 1/90000 s (8.5 to 16.7 ms) by rendition (for
     540p it is the largest negative composition offset, 850). Chromium's
     `buffered` for Mux's first 540p segment is [0.043, 4.005]
     (diagnosis 9.4); A gives [0.04267, 4.00497], FFmpeg's times give
     0.0521 at the start. hls.js sets `timestampOffset` to -0.0426667 =
     -3840/90000 so that A's first frame lands on 0.
   - **B, a fresh libavformat demuxer per append** (init + segment through
     the custom I/O): FFmpeg 9.0.2 in-process gives the same shifted
     times as `ffprobe`.
   - **Decoder configuration for A**: the `avcC` payload as extradata of
     the H.264 decoder and the AudioSpecificConfig of the `esds` as
     extradata of the AAC decoder. The frames that come out are equal in
     RGBA (`Scaler`, hash per frame) to those of M14's path (demuxer and
     its decoder): 96 of 96 frames of Mux's 720p segment 1, 25 of 25 of
     `vb-1`. libavformat on the init segment alone also opens (0.55 ms
     video, 0.80 ms audio) and gives the codec parameters, without color
     tags or profile (it has no frame to read).
   - **Cost of one append** (median; B includes the copy of init +
     segment into one buffer):

     | Segment | A, frame table only | A, frames copied out | A, in 64 KiB appends | B, open + read |
     |---|---|---|---|---|
     | 2160p segment 7, 19.8 MB, 96 frames | 0.002 ms | 6.1 ms | 8.0 ms | 30.8 ms (max 34.9; the open alone 29.2) |
     | 720p segment 1, 1.57 MB, 96 frames | 0.001 ms | 0.32 ms | 0.41 ms | 4.2 ms |
     | audio segment 0, 99 KB, 188 frames | 0.002 ms | 0.008 ms | 0.011 ms | 0.20 ms |

     B's cost is `avformat_find_stream_info`, which decodes frames to find
     the stream parameters. Chromium takes 32 to 47 ms from `updatestart`
     to `updateend` for 16 to 20 MB and 2 ms for audio (diagnosis 8).
   - **Broken segments** (`v-1-*`; Chromium in diagnosis 9.3):

     | Segment | A (spike) | B | Chromium |
     |---|---|---|---|
     | `mdat` cut in half | holds 9,191 bytes, no frame yet (the spike parses whole boxes) | 11 packets | the 10 complete frames, then an error at the next append |
     | `moof` claims 16 MiB | holds 18,687 bytes and waits | all 25 packets | waits, buffers nothing |
     | 1500 random bytes in the `mdat` | 25 frames; the NAL unit lengths of samples 11 and 12 do not fill their samples (no false finding on the 63 Mux video segments and the test streams) | 25 packets, no error | code 3 at the append ("Failed to prepare video sample for decode") |

   - **C boundary**: A needs two new functions (a decoder from a codec and
     its configuration bytes, a packet from bytes with its times) and two
     `unsafe` blocks on the Rust side of the same kind as the existing
     ones; the parser is safe Rust. B needs no new function, or one more
     (an open without `avformat_find_stream_info`) to lower its cost.
2. **Decoding packets from track buffers.** A decoder from the `avcC` of
   540p fed with the packets of segment 0, then Mux's 720p init segment
   and segment 1, then from 720p to 2160p:

   | Switch | Threads | Drain of the old decoder | Open of the new one | First frame of the new size (new decoder / same decoder with `AV_PKT_DATA_NEW_EXTRADATA`) |
   |---|---|---|---|---|
   | 540p to 720p | 1 | 0 frames held | 0.03 ms | 8.3 ms / 7.9 ms |
   | 540p to 720p | 8 | 8 frames, 1.65 ms | 0.26 ms | 5.9 ms / 7.1 ms |
   | 720p to 2160p | 8 | 8 frames, 2.75 ms | 0.31 ms | 63 ms / 64 ms |

   In every case all frames come out once, in order, and the first frame
   of the new size has the presentation time of the new segment's first
   frame (4.004956 s, 8.008956 s): the size changes exactly at the
   segment boundary. Steady decode cost: 540p 1.47 ms a frame and 720p
   2.66 ms with one thread; with 8 threads 0.41, 0.68 and 5.4 ms (2160p).
   Audio: segment 0 of `audio-hi-0`, 1 of `-med-0`, 2 of `-lo-0` and 3 of
   `-hi-0` share one init segment (the same AudioSpecificConfig); one
   decoder takes all four: 797 packets, 797 frames, 816,128 samples (the
   sum of the `trun` durations), no repeated time stamp. An AAC decoder
   opens in 0.36 to 0.97 ms.
3. **Where coded frame processing runs.** A's frame table costs
   microseconds; the copy of the frame bytes is the cost of an append:
   6.1 to 8.0 ms for the largest segment of the stream (19.8 MB), against
   Chromium's 32 to 47 ms.

One more fact came from a new probe case (`mse-playback.json`,
`start-gap-threshold`, three equal runs): with the data shifted by
`timestampOffset`, Chromium starts playback from 0 (`readyState` 4, the time
runs) when the first frame is at 0.98 s or earlier; at 1.03 s `readyState`
is 1 and the time stays at 0.

## Decision

### 1. The objects and where their state lives

**Engine.** The state of every `MediaSource` and `SourceBuffer` lives in
the engine, in the document's media state (`engine/src/media/source/`, a
new module beside `select.rs` and `load.rs`): a table of `MediaSource`
records by id (`readyState`, `duration`, the attached element, the list of
its buffers, the live seekable range) and a table of `SourceBuffer` records
(`mode`, `updating`, `timestampOffset`, the append window, the parser state,
the generate-timestamps and group times of the coded frame processing, the
handle of its track buffers). The algorithms of the specification run
there, not in the bindings.

**Bindings.** `swb-web` binds `MediaSource`, `SourceBuffer` and
`SourceBufferList` from the IDL of the specification (copied into
`crates/web/idl/` under the W3C Software and Document License, ground rules
2026-10-22; the members that
Chromium has, diagnosis 9.3; not `appendBufferAsync`, not the
`audioTracks`, `videoTracks` and `textTracks` of a buffer, not
`handle`). A wrapper holds the record's id; every member calls a new
`EngineHost` method (`media_source_command`, `source_buffer_command`, and
cheap reads, section 4). `SourceBufferList` objects are kept per source (the
same object on each read of `sourceBuffers` and `activeSourceBuffers`).

**Byte stream and track buffers: `swb-media`.** A new module
`crates/media/src/mse/` holds the parts that need no FFmpeg: the ISO BMFF
segment parser (section 2), the track buffers and coded frame processing
(section 3), eviction (section 5) and the packet feed of the pipeline
(section 6). It is plain safe Rust with unit tests on the test streams and
compiles in every build; the engine calls it.

**The object URL.** `URL.createObjectURL(mediaSource)` makes a
`blob:ORIGIN/UUID` URL as for a `Blob` and stores an entry of a new kind in
`BlobUrls` (the source's id instead of bytes); the binding tells the engine
(`EngineHost::media_source_url(id, url)`), which keeps the map from URL to
source in the document. `revokeObjectURL` removes both. A `fetch()` or
`XMLHttpRequest` of such a URL is a network error (`TypeError`, measured).
The resource selection of the element (`select.rs`), when its URL is a
`blob:` URL that maps to a `MediaSource`, attaches the source instead of
fetching (section 7). An entry does not keep the source alive beyond the
document (the store lives as long as the document, as for blobs).

**Attachment.** One element per source: a source whose `readyState` is not
`closed` fails a second attachment (code 4, measured); a source detached by
`load()` or by removing `src` cannot be attached again in Chromium (code 4,
measured: "a source can be attached once"); swb does the same (a flag
"was attached" on the record).

**`isTypeSupported`** (also the check of `addSourceBuffer` and
`changeType`): the syntax rules of diagnosis 9.3 (type and parameter name
case-insensitive, optional quotes, a missing closing quote accepted, white
space ignored, `codecs` required and non-empty, other parameters ignored,
the argument converted to a string, no argument or a Symbol a `TypeError`).
`true` exactly for `video/mp4` and `audio/mp4` whose every codec is one
that swb's byte stream parser and FFmpeg build handle:
`avc1.XXXXXX` and `avc3.XXXXXX` (six hex digits, any case; the prefix is
case-sensitive) in `video/mp4` (`avc1` in `audio/mp4`: unmeasured, a
probe row of step 3a), and `mp4a.40.2`, `mp4a.40.5`, `mp4a.40.29`,
`mp4a.67` in either. Chromium also answers `true` for `flac`
and `opus` in MP4, VP9 and AV1 in MP4 and WebM, `audio/mpeg`, `audio/aac`
and `video/mp2t`; swb answers `false` for them in M15 (a departure: no
parser for those byte streams yet; each is a backlog item). A page then
chooses another type (hls.js asks for `audio/mpeg` only for MP3 renditions;
Mux's are AAC).

**Without the `media` feature** (works item 12): `MediaSource`,
`SourceBuffer` and `SourceBufferList` exist with their full surface (ADR
0047 section 3: the element API exists in full); `isTypeSupported` answers
`false` for every type and `addSourceBuffer` throws `NotSupportedError`. So
`Hls.isSupported()` is false and the player sets the master playlist as
`src` and shows its error dialog, as today.

**Absent**: `ManagedMediaSource` (Chromium has none; hls.js then takes
`MediaSource`), `MediaSourceHandle` and `MediaSource.prototype.handle`
(they come with workers, backlog). `MediaSource.canConstructInDedicatedWorker`
exists and is `false` (Chromium: `true`; swb has no worker MSE).

### 2. The ISO BMFF byte stream

The parser of a `SourceBuffer` follows the MSE byte stream format for ISO
BMFF and ISO/IEC 14496-12; it is option A of the spike.

- **Boxes.** It scans top-level boxes: a 32-bit size, the type, a 64-bit
  size when the size is 1, 16 more header bytes for `uuid`. A size of 0
  (to the end of the file) or a size below the header is an error. Known
  top-level types: `ftyp`, `moov` (the init segment), `styp`, `moof`,
  `mdat` (a media segment), and the boxes that are accepted and skipped:
  `sidx`, `ssix`, `prft`, `emsg`, `free`, `skip`, `uuid`, `udta`, `meta`,
  `pdin`, `mfra`. Any other type is an error at once, without waiting for
  its bytes (Chromium fails 4,096 random bytes at once). Inside `moof` and
  `moov`, unknown boxes are skipped (Mux has two `uuid` boxes in each
  `moof`).
- **Partial boxes.** The bytes of an incomplete box are held between
  appends; complete boxes are parsed from the appended bytes in place, so
  only the tail of an append is copied into the held buffer. A `moof` is
  parsed when it is complete. In an `mdat`, each frame of the last `moof`
  goes to coded frame processing as soon as its bytes are there (the
  frames of a cut `mdat` that are complete are buffered, measured). The
  held bytes of an `mdat` are those from the lowest data offset of a frame
  not yet processed to the end of the received bytes; in the usual layout
  (frames in `trun` order, as Mux's and the test streams) that is the one
  incomplete frame, but two `traf`s whose frames are not in `mdat` order
  can hold more (bounded by the `moof` limit and the quota, section 8).
- **A box that never completes** (a `moof` that claims 16 MiB): the
  parser waits, as Chromium does. The held bytes count against the
  buffer's quota (section 5), so a page that keeps appending to an endless
  box gets `QuotaExceededError` from `appendBuffer`, never unbounded
  memory.
- **The init segment.** `moov` with `mvex`/`trex` (without `mvex` the
  segment is not fragmented: an error). Per `trak`: `tkhd` (track id),
  `mdhd` (time scale, above 0), `hdlr` (`vide`, `soun`), the one entry of
  `stsd`: `avc1`/`avc3` with `avcC` (and `pasp` for the aspect ratio,
  `colr` for the color tag, as ADR 0047 section 9 uses the stream's tag),
  or `mp4a` with `esds` (object type 0x40, or 0x66 to 0x68 for MPEG-2
  AAC; the DecoderSpecificInfo is the decoder's configuration); the
  `trex` defaults. Encrypted entries (`encv`, `enca`) and other codecs are
  an error. Tracks must match the buffer's type (an audio init segment in
  a video buffer is an error, measured). An init segment may come again at
  any time, with the same or another configuration (a rendition switch:
  measured, no `changeType` needed); it applies to the frames that follow.
  An edit list (`edts`) shifts the frames as in Chromium (step 3a added a
  probe case with one; Mux's and the test streams have none).
- **The media segment.** `moof` with `traf`s: `tfhd` (track id, which
  must be in the init segment; the defaults; `default-base-is-moof`),
  `tfdt` (version 0 or 1; required), `trun`s (data offset, first sample
  flags, per-sample duration, size, flags, composition offset, signed in
  version 1). A frame's decode time is `tfdt` plus the durations before
  it, its presentation time the decode time plus the composition offset
  (no shift: Chromium's times, spike 1); it is a random access point when
  `sample_is_non_sync_sample` is clear. Data offsets count from the start
  of the `moof` (`default-base-is-moof`, and the first `traf` without
  it); a `tfhd` with `base-data-offset-present` names an offset in a file,
  which a byte stream does not have: an error (Chromium not measured;
  step 3a adds a probe row). Every frame's bytes must lie inside the
  `mdat` that follows the `moof`.
- **Checks at the append** (Chromium fails these at the append, not at the
  decode): an H.264 sample must be a sequence of NAL units whose length
  fields (size from the `avcC`) fill it exactly, each with a forbidden
  zero bit of 0 (spike: finds the noise of `v-1-noise` and nothing in the
  real streams); an AAC sample must not be empty. Limits: section 8.
- **`abort()`** resets the parser: the held bytes and the current `moof`
  go, the frames already processed stay (measured: 0.08 to 0.12 s
  buffered after `abort()` in a segment); the next append must start at a
  box (else an error, measured); the init segment's state stays. While a
  segment is parsed in part, setting `timestampOffset` or `mode` throws
  `InvalidStateError` (measured).
- **Errors**: the append error algorithm of the specification: reset the
  parser, `updating` false, `error` then `updateend` (tasks), then the end
  of stream algorithm with a decode error. With the element at
  `HAVE_NOTHING` that is code 4 and the source closes (its buffers are
  removed); later it is code 3 and the source is `ended` (both measured).
  The messages are Chromium's (`CHUNK_DEMUXER_ERROR_APPEND_FAILED:
  RunSegmentParserLoop: stream parsing failed` for code 4; the probe rows
  give the text of code 3).

### 3. Coded frame processing and track buffers

**The algorithm** is the specification's "coded frame processing" and the
algorithms it calls (<https://w3c.github.io/media-source/>), per frame,
with the rules that Chromium shows (diagnosis 9.3):

- **Times are integer microseconds**, and every comparison of the
  algorithm is on integers. A frame's time converts from ticks as
  round(ticks × 10^6 / time scale), for each frame from its own tick count
  (the `tfdt` plus the sum of the durations before it, in ticks), never by
  adding rounded values. `timestampOffset`, `appendWindowStart` and
  `appendWindowEnd` convert as round(seconds × 10^6) when the page sets
  them. This matters at once for the target: hls.js sets
  `timestampOffset` -0.0426667 and Mux's first frame is at 3840/90000 =
  0.0426666… s; in floating point seconds the sum is -3.3e-9, below the
  window start 0, and the window rule below would drop the whole first
  GOP. In integers both are 42,667 µs and the first frame is at 0, as in
  Chromium (`buffered` from 0 after the offset). A unit test uses Mux's
  offset and first segment; step 3a adds a probe row with an offset that
  puts the first frame 1 to 3 µs below 0.
- `timestampOffset` is added to both times; any finite value, also
  negative (hls.js: -0.0426667).
- `mode = "sequence"`: the group start time sets the offset, so segments
  follow one another whatever their `tfdt` (measured order 2, 0, 3, 1 gives
  [0, 4]); `abort()` keeps the offset. `"segments"` is the default.
- A discontinuity (a decode time that goes back, or jumps by more than two
  frame durations) ends the coded frame group and asks for a new random
  access point.
- The append window: a frame is kept when its presentation time is at or
  after `appendWindowStart` and its end at or before `appendWindowEnd`;
  a dropped frame makes the following frames wait for the next random
  access point, so the window cuts whole GOPs (measured: window 0.5 to 1.5
  keeps [1.08, 1.48]). The window applies after the offset; with the
  default start 0, frames before 0 are dropped silently. No partial trim
  of audio frames in M15 (backlog: a probe of an audio frame across the
  window start).
- Overlaps: a new frame removes the frames of the track buffer whose
  presentation time lies in its interval, and the frames that depend on
  them up to the next random access point; a frame that only starts inside
  an older frame removes that one only for video and only when it starts
  within 1 µs of it (the specification's coded frame processing,
  <https://w3c.github.io/media-source/#sourcebuffer-coded-frame-processing>,
  the step for a frame that starts inside an existing frame; unmeasured in
  Chromium). An audio frame that starts inside an older audio frame keeps
  the older one (the same step; unmeasured, a probe row of step 3a).
  Measured: a segment 0.5 s later replaces from its key frame; one 0.02 s
  later leaves [0.08, 1.10].
- `remove(start, end)`: the frames in [start, the next random access point
  at or after end) go, with their dependents up to the next random access
  point (measured: `remove(1.5, 2.5)` leaves [0.08, 1.48] and [3.08,
  4.08]); `updatestart`, `update`, `updateend` as tasks; a range outside the
  data is a no-op with the three events. A `remove` that takes the frame at
  the playhead does not change `currentTime` or `readyState` at once
  (measured); section 6 says what playback does.
- Duration: frames past the current duration grow it (the duration change
  algorithm, `durationchange`).

**Track buffers.** One track buffer per track of the buffer's init segment
(at most one video and one audio track per `SourceBuffer` in M15; a muxed
buffer has two). A track buffer holds its frames in decode order: per frame
the decode and presentation time (microseconds, after the offset), the
duration, the key flag, the index of the decoder configuration that was
current when it was appended (a list of configurations per track buffer:
init segments with new bytes add one), and the bytes as an `Arc<FrameBytes>`
(one allocation per frame, which carries its charge on the byte lease; the feed
of section 6 clones the `Arc`, not the bytes). An index by presentation time of the random access points answers
the lookups of seeks, removals and eviction. Each frame costs memory
beyond its bytes (the `Arc`, the table entry): it is charged as its size
plus 64 bytes against the quota and the page budget (section 5), and a
track buffer holds at most 1,000,000 frames, so that a page of 1-byte
frames cannot hold memory that no budget sees.

**`buffered`.** Of a buffer: the intersection of the ranges of its track
buffers; the ranges of a track buffer are the union of the frames' [pts,
pts + duration), with gaps of at most one frame duration of that track
merged (measured with frames of equal duration: 0.04 s merges, 0.05 s does
not). Which duration counts when they differ is not measured: Mux's video
has frame durations of 3754 and 850 ticks, so "the largest" gives 41.7 ms
and "the previous frame's" 9.4 ms, and hls.js's gap handling depends on
the answer. Step 3a adds probe rows (Mux's 540p segment 0, then segment 1
shifted by 0.01 to 0.04 s; audio gaps of 0.02 and 0.03 s) and sets the
rule from them; until then the rule is the largest frame duration seen in
the track. Of the element: the intersection
of the active buffers' ranges; a buffer with an init segment and no frames
makes it empty; a buffer without an init segment is left out; after
`endOfStream()` the last range of each buffer extends to the highest end
(measured). The range list of a track buffer is kept sorted and updated
incrementally: an insert, a removal or an eviction changes only the ranges
around the frames it touches (a loop of one-frame appends over a large
buffer stays linear). A track buffer has at most 4,096 ranges; an append
that would make more is an append error (a hostile page can make one range
per frame; Chromium's limit, if any, is not measured). A read copies the
ranges.

### 4. Threads and events

**An append runs on the page thread, in a task.** `appendBuffer(data)`
checks (the "prepare append" steps: removed buffer, `updating`, the
element's error, an `ended` source opens again with `sourceopen`, the
eviction and the quota of section 5), takes the bytes, sets `updating`,
queues `updatestart`, and queues an append entry in the media task queue of
the engine (as the `Entry::Select` marker of `engine/src/media/`). The page
pump runs the entry as its own task: the segment parser loop and the coded
frame processing over the whole append, then `updating` false, `update`,
`updateend`, and the element's state changes with their events
(`durationchange`, `resize`, `loadedmetadata`, `loadeddata`, `canplay`,
`canplaythrough`, `progress`, in the order of section 7). `remove()` runs
the same way. The spike's numbers decide it: an append costs 6 to 8 ms for
the largest segment of the stream (Chromium: 32 to 47 ms), 0.3 to 0.4 ms
for a 720p segment, microseconds for audio; the parser and the coded frame
processing have no blocking call. A pipeline thread would add a channel,
a second copy of the buffer state for the cheap reads, and an order between
threads that the tests would have to pin down.

**Work per task.** One append entry processes at most 100,000 frames and
about 500,000 steps of work (section 8: each frame counts 32 steps, and
the track buffers count each GOP, frame and range that a lookup, a cut, a
recompute of the ranges or a sweep visits); it stops at the first frame
boundary past either. If the append has more, the entry queues a
continuation entry and the next task goes on from there (`updating` stays
true; `update` and `updateend` come after the last part). So an append can
take more tasks than its frame count says: a frame that overlaps old
frames recomputes the ranges around them, and the steps of that count. Each
of Mux's segments finishes in one task when appended in order (at most
6,500 steps); a re-append of Mux's audio over the same times (each frame
replaces one) takes up to 1.3 million steps, three tasks. A hostile append
cannot hold the page thread for long: a task takes at most about 50 ms in a
release build (the budget, about 6 ms, plus the worst case of one frame,
about 40 ms). In virtual time the continuations run before virtual time
moves, so an append still completes at the page time of its call (test
`an_append_of_many_tasks_completes_at_the_time_of_its_call`: 22 tasks).

**The bytes.** `appendBuffer` copies the bytes of its argument (an
`ArrayBuffer` or a view) and leaves the buffer attached (Chromium does not
detach it, measured in step 3a). The frames are then copied once out of the
segment into their `Arc<FrameBytes>`, so that a removal frees the bytes of the
frames it takes (a frame never keeps a whole segment alive).

**Events** are tasks of the media element event task source (ADR 0047
section 10, ADR 0028 section 7), each with its microtask checkpoint:
`updatestart`, `update`, `updateend`, `error`, `abort` at the buffer;
`sourceopen`, `sourceended`, `sourceclose` at the source;
`addsourcebuffer`, `removesourcebuffer` at the lists. Two buffers update
independently (measured). `abort()` while `updating` (the append entry has
not run): the entry is dropped, `abort` then `updateend`, no `update`
(measured order). A second `appendBuffer`, `remove`, `timestampOffset=`,
`mode=`, `appendWindow*=`, `changeType`, `endOfStream()` or `duration=`
while a buffer updates throws `InvalidStateError`; `buffered` and `abort()`
do not (measured).

**Cheap reads.** The page reads `currentTime` 5,931 times, `paused` 4,568
and `buffered` 1,324 times in 51 s (diagnosis 8). A read of one member
must not build the whole `MediaInfo` record, run the DOM change processing
when no media element changed, or allocate the strings and range lists of
the members it does not return. Step 3a splits the read into one host call
per member (or a member selector) and keeps the source's and the buffers'
`buffered` ranges computed (section 3); a read of `currentTime` reads the
media clock. Budget, measured by step 3c on the hero: each of these reads
at most 2 µs in a release build (`buffered` at most 5 µs with 3 ranges).

**Virtual time.** The append entry is a queued task, so virtual time does
not move between `appendBuffer` and `updateend`: an append completes at the
page time of its call, on every run. Tests assert that `updateend`'s
`performance.now()` equals the time of the call in virtual time, and that
the order of the events equals Chromium's. Waiting for an append is never
pending work of the pipeline (section 6).

### 5. The quota and eviction

**Limits per `SourceBuffer`** (diagnosis 9.5): 150 MiB of coded frame bytes
for a buffer whose init segment has a video track (Chromium accepted 149.3
MiB and refused the next 3.2 MB), and about 10.4 MiB for an audio-only
buffer (Chromium: 334 appends of 31.9 KB accepted). swb counts the frame
bytes plus 64 bytes per frame (section 3) plus the held bytes of an
incomplete box; Chromium's figures are appended segment bytes, with the
boxes. Step 3a calibrates both limits so that the probe rows `quota-video`
and `quota-audio-bytes` give Chromium's counts with the test streams. The
quota is per `SourceBuffer`: a muxed buffer has one quota for its two
tracks, and its eviction removes, from the start, a video GOP and the audio
frames of the same time range together, until the new bytes fit.

**The page budget.** All track buffers and held bytes of a page draw on the
media byte budget of ADR 0047 section 5 (`Loader::media_budget()`, 512 MiB,
shared with the byte caches of the media resources). The budget's methods
are `pub(crate)` in `swb-net` today and its `Reservation` type belongs to
the fetch API, so step 3a adds a small public handle in `swb-net` for the
track buffers: a lease on the media budget with a `try_grow` that fails at
once (never waits) and a `shrink`, which gives its bytes back when it is
dropped. An append grows the buffer's lease; a frame's bytes go back when
the frame's last clone drops (so the frames of a GOP that the feed still
holds stay counted, section 6). The lease never takes more than the
budget: the byte caches of media resources may take their floor over the
limit (ADR 0047 section 5), and when they hold the whole budget an append
gets `QuotaExceededError` until they shrink. So the quota of a buffer is the
smaller of its own limit and what the page has left; three 4K players
(160 MiB each with audio) fit, a fourth gets `QuotaExceededError` sooner,
and hls.js frees its back buffer on that error (diagnosis 8). The decoded
frame budget (2 GiB per process) and the bound of 16 open pipelines (ADR
0047 section 6) are unchanged: an MSE element's pipeline is one of the 16,
and a suspended MSE pipeline keeps its track buffers (they are the only
copy of the data) and frees its decoders and threads.

**Eviction** runs inside `appendBuffer` (the specification's coded frame
eviction, in "prepare append"), before the bytes are taken: when the bytes
held plus the size of the new append exceed the quota, whole GOPs go from
the start of the buffer (the lowest presentation times), each GOP from its
random access point to the next, until the new bytes fit; never the GOP
that contains `currentTime` or any GOP after it (measured: with the
playhead at 10 s the data from 0 to 9 s goes first; at 0.5 s nothing
goes). If the bytes still do not fit, `appendBuffer` throws
`QuotaExceededError` synchronously, fires no event and leaves the source
open (measured).

### 6. The pipeline's input: a packet feed from the track buffers

**A second input.** ADR 0047's pipeline reads its packets from a demuxer on
the demux thread. For an element with a `MediaSource` the demux thread
reads them from the track buffers instead (the "feed"): the rest of the
pipeline (the audio decode and resample, the video thread, the queues, the
clock, the frame budget, suspend) stays as it is, and the watchdog with the
one change below ("The end of the data and gaps"). The
input is an enum in `decode.rs` (`Demux` over a byte source, or `Feed`
over the shared track buffers); the seeks and the end of the data differ.

**Sharing.** The track buffers of a `SourceBuffer` are an
`Arc<Mutex<TrackStore>>` with a condition variable. The page thread holds
the lock to insert or remove frames (the parsing and the copy happen before
it takes the lock) and to compute `buffered`; the feed holds it to take the
next frames (it clones their `Arc`s) and to find a random access point. No
lock is held while decoding or across an FFmpeg call. An append or a removal
wakes the feed. The feed's wait has the pipeline's commands in its
predicate: a stop, a seek, a suspend, a close, `endOfStream()`, a removal
of its data and the watchdog's notify (ADR 0047 section 11) also wake it,
and it checks its generation after each wake. A test closes the element
while the feed waits and checks that the thread ends.

**Which buffers play.** A source can have several buffers with a video
track (Chromium accepts two video buffers, diagnosis 9.3). The feed reads
the first buffer in `sourceBuffers` order that has a video track and the
first that has an audio track; these are the `activeSourceBuffers`. The
other buffers buffer and evict as usual and are not played, and the
element's `buffered` leaves them out. Chromium's choice in this case is
not measured (hls.js uses one buffer per kind).

**Decoders from the init segment.** Two new C functions (ADR 0047 section
4 rules: checks of every argument, opaque handles): a decoder for a codec
(H.264, AAC) from its configuration bytes (the `avcC` payload or the
AudioSpecificConfig) with the track's time scale, the thread count and
`max_pixels` of ADR 0047 sections 6 and 11; and a packet from bytes with its
times, flags and time scale (the bytes are copied into FFmpeg's padded
packet buffer: 20 MB per 4 s at 2160p). The frames are equal to those of
the demuxer path (spike 1). The color tags are the `colr` box of the sample
entry when present, else the frame's tags (the SPS), then the untagged rule
of ADR 0047 section 9.

**The feed's position.** It reads each track in decode order from a
position. A seek (and the start) puts it at the random access point at or
before the target in each track (the frames before the target are decoded
and dropped, as in ADR 0047 section 7). To keep playback steady while a
page appends over the data ahead (hls.js's down switch, diagnosis 3.9), the
feed **finishes the GOP it has started** from its own clones of that GOP's
frames, whatever an append or a removal does to the track buffer meanwhile;
at the end of the GOP it looks up the next random access point at or after
the GOP's end in the current track buffer. Measured case (diagnosis 3.9):
720p segment 1 was appended, then 360p segments 1 and 2 over the same
range 48 ms later, and Chromium showed 720p from 3.99 s and 360p from 7.96
s; with Mux's one key frame per segment this rule gives the same.

The snapshot point: when the feed needs the first frame after a GOP (or
at the start, or after a seek), it takes the whole next GOP of the track
(clones of the frames' `Arc`s) under the track store's lock. An append's
coded frame processing and a removal take the same lock, so the order of
the two is the order in which they take the lock. In real time that
depends on thread timing, as in Chromium (where the 48 ms case also
depends on how far ahead the decoder runs). In virtual time the feed's
step runs when the pipeline's update brings it there, which is not
ordered against page tasks; the test of the 3.9 case accepts either GOP
at the switch point and checks that no frame is lost and the sizes
change only at GOP boundaries. The snapshot keeps the frames of at most
one GOP per track alive after they leave the track buffer; their bytes
stay charged to the page budget until the snapshot drops them (section
5), so a hostile GOP cannot double memory unseen.

**A new configuration.** A frame whose configuration index differs from
the decoder's: the feed drains the decoder (its delayed frames come out),
opens a decoder for the new configuration (new thread count and frame
budget share for the new size), and continues at that frame, which is a
random access point (a frame after a new init segment that is not one is
dropped by the coded frame processing). Measured: no frame lost, the first
frame of the new size at its time, 6 to 8 ms to the first frame at 720p
and 63 ms at 2160p with 8 threads, so the queue of decoded frames (6 frames,
250 ms at 24 fps) covers it when the feed runs ahead of the clock. A
configuration with the same bytes keeps the decoder (Mux's three audio
groups share one). Not `AV_PKT_DATA_NEW_EXTRADATA` on the old decoder: it
works for H.264 at the same cost, but keeps the thread count of the old
size, and does not cover a change of codec (`changeType`).

**`resize` and the natural size.** `videoWidth` and `videoHeight` change
when the first frame of a new size becomes the current frame, not at the
append (measured); the pipeline reports the size of each frame that
becomes current (today it reports it at the metadata) and the engine fires
`resize` then. The first natural size comes from the init segment (`avc1`
width and height with `pasp`) at `loadedmetadata`.

**The end of the data and gaps.** At the end of what is buffered, the feed
waits on the condition variable (no drain: a decoder that is not drained
keeps its last frames back, so playback stops about 0.1 s before the
buffered end, as Chromium's `waiting` at 0.96 to 0.98 s with data to 1.08
s, measured). The queue runs dry, the element fires `waiting` and goes to
`HAVE_CURRENT_DATA` (2), the clock stops (ADR 0047 section 7). A gap in the
track buffer is the same: playback stops before it and **never skips it**
(measured: no skip for 6 s, `ended` never fires); gaps of at most one frame
are merged (section 3) and crossed. When an append fills the data, the
feed continues and the element fires `canplay`, `playing`,
`canplaythrough`, `progress` (measured order). In virtual time a feed that
waits for an append has no pending work (the page's tasks bring the data),
so the clock can jump as for a stalled network.

**The watchdog.** ADR 0047's watchdog fails a pipeline with code 3 when its
owner needs data and its threads made no progress for 10 s. A feed that
waits for an append waits for the page, not for a stuck decoder or
network thread: Chromium plays on after a stall of 15 s under the slow
replay (diagnosis 3.9). So the feed's wait at the end of the buffered
data or before a gap is not "needs data" for the watchdog: the owner does
not register the pipeline with the watchdog while the feed has no frame
to give and the track buffers have no data ahead of its position. The
no-progress limit applies again from the next append or removal that
gives the feed a frame. A test stalls a playing MSE element for 30 s (in
virtual and in real time) and then appends: playback continues, no
error.

**`readyState`** comes from the buffered ranges at the current position
and the decoded data: `HAVE_METADATA` (1) when all buffers have an init
segment and the position is not in the element's `buffered` ranges or the
frame at a seek target is not decoded yet; `HAVE_ENOUGH_DATA` (4) when it is
(Chromium goes from 1 to 4 in one step, as for files); `HAVE_CURRENT_DATA`
(2) at an underrun. Before the first range: at `currentTime` 0, a first
buffered range that starts by about 1 s counts as covering the position
(measured at the start only: data from 0.98 s plays from 0, data from
1.03 s does not; Mux's data starts at 0 after hls.js's offset), and the
clock runs from 0 through the gap with the first frame shown. A seek to a
position before a range is unmeasured: step 3b adds probe rows (a seek to
0 after a pause, a seek to 5 s with data from 5.9 s) and follows them. A
seek target within the last frames of the buffered data waits for more
data, as the decoder holds those frames back (measured: `readyState` 4 at
2.0 s and 1 at 2.05 s with data to 2.08 s, so the threshold lies between
0.03 and 0.08 s before the end). Step 3b uses the frames that the decoder
holds back as the rule and extends the probe row
`ready-state-near-buffer-end` to targets 2.01 to 2.04 s.

**Seeks.** A seek inside the buffered ranges: the feed moves to the random
access point at or before the target in each track and the decoders are
flushed; the events are those of a seek with data (`seeking`, `waiting`,
`seeked`, `canplay`, `playing` while playing, measured in diagnosis 3.3).
Outside them: `seeking` stays true and `readyState` is 1 until an append
covers the target; data elsewhere does not end it (measured). A seek past
the buffered end with `duration` Infinity sets `currentTime` to the last
buffered end (measured: 2.5 becomes 2.08).

**`endOfStream()`**: the source goes to `ended`, `sourceended`, the
duration becomes the highest buffered end (`durationchange`); the feed
drains the decoders at the end of each track buffer; playback reaches the
duration and fires `pause` then `ended` (measured); `readyState` stays 4.
With an error argument: code 2 (`network`) or 3 (`decode`) with Chromium's
messages; with no data: code 4 and the source closes (measured).

**Reopening.** An `appendBuffer` or a `remove` on an `ended` source sets it
`open` and fires `sourceopen` before `updatestart` (the "prepare append"
and the `remove` steps; hls.js's quality menu relies on it, diagnosis 3.9).
A feed that has drained its decoders treats new data like a seek to its
position: flush, then the next random access point at or after the end of
the last frame it fed. If the page sets `duration` beyond the data and does
not call `endOfStream()` again, the element waits at the end with
`readyState` 2, as Chromium did in one run of the quality menu (diagnosis
3.9).

**Audio and video over a rendition switch.** Each track has its own
configuration list and decoder; the clock stays the audio clock (ADR 0047
section 7). An audio group change appends the new init segment and
segments over the same range: same configuration bytes, same decoder; the
feed's GOP rule applies to audio frames (each one a random access point),
so the samples already in the ring play and the new frames follow at their
times without a gap (spike 2: no repeated or missing time stamp). Works
item 9 measures the sync with the trace of M14.

### 7. The element with Media Source Extensions

- **Resource selection** (HTML and MSE "attaching to a media element"):
  `src` (or a `source`'s URL) that is a Blob URL of a `MediaSource` in
  this document: if the source is `closed` and was never attached, attach
  it: the source becomes `open` and `sourceopen` is queued after
  `loadstart`; `networkState` `NETWORK_LOADING`, `readyState` 0,
  `duration` NaN (measured). Otherwise (revoked URL, attached elsewhere, a
  second attachment): code 4 `MEDIA_ELEMENT_ERROR: Format error`. `src`
  set and the URL revoked in the same task gives the error too (the
  selection runs later, measured). `currentSrc` is the Blob URL.
- **Detaching** (`load()`, `src` removed, the element's load algorithm):
  the source closes: `readyState` `closed`, `duration` NaN, its buffers
  removed (`removesourcebuffer` per buffer), `sourceclose`; the element
  fires `abort` and `emptied` (measured order: `abort`,
  `removesourcebuffer`, `sourceclose`, `emptied`); a read of a removed
  buffer's `buffered` throws `InvalidStateError`.
- **`duration`**: NaN until the first init segment; then the init
  segment's duration if it has one (`mehd`, or a non-zero `mvhd`
  duration: the specification; Chromium is unmeasured, step 3a adds a
  probe row with a `mehd`), else Infinity (measured: NaN to Infinity);
  `ms.duration = x`
  sets it (below the highest buffered end: `InvalidStateError`; NaN or
  negative: `TypeError`); `endOfStream()` sets the highest end. Each change
  fires `durationchange`.
- **`seekable`**: [0, duration] for a finite duration; for Infinity, the
  live seekable range if set, else [0, the highest buffered end]
  (measured: [0, 12.08] for data from 10 s), else empty.
- **Events in order** (diagnosis 9.4 and 9.11 point 6): `loadstart`,
  `sourceopen`; when every buffer in `sourceBuffers` has received an init
  segment (the specification's "initialization segment received"
  algorithm; measured: `readyState` stays 0 until every buffer has one)
  `durationchange`, `resize`, `loadedmetadata` (`readyState` 1). In the
  probe with Mux's real segments (diagnosis 9.4) these events came after
  the first media segment; whether that follows from the order of the
  probe's appends or from another rule is open, so step 3a adds the
  probe's append order to the tests and compares the page's order of
  appends and events with the log of diagnosis 3.1. With the
  first data at the
  position `loadeddata`, `canplay`, `canplaythrough` together, then
  `progress`; at the end of the data `waiting` (`readyState` 2); after
  `endOfStream()` and the end `pause`, `ended`. The page's own log
  (diagnosis 3.1) is the check: `loadstart`, `sourceopen`,
  `durationchange` (the `duration` setter), the appends,
  `durationchange`, `resize` (960 x 540), `loadedmetadata`, `loadeddata`,
  `canplay`, `canplaythrough`.
- **`progress` and `suspend`** of a media resource do not apply to the
  bytes of a `MediaSource` except the `progress` after appended data
  (measured); no `stalled`.
- **`HTMLMediaElement.textTracks`** (step 3a): a `TextTrackList` object,
  the same on every read, with `length` 0, indexed access, `getTrackById`,
  `onchange`, `onaddtrack`, `onremovetrack` and the `EventTarget` methods,
  so that hls.js's test `textTracks && 'onchange' in textTracks` passes
  (without it hls.js stops silently, diagnosis 4). Step 4 fills it.

### 8. Limits for hostile appends

| What | Limit | When it is passed |
|---|---|---|
| Bytes of one append | the buffer's quota (section 5) | `QuotaExceededError` from `appendBuffer`, no event |
| Appends in flight | one per buffer (`updating`) | `InvalidStateError` |
| Bytes held for an incomplete box | count against the quota | `QuotaExceededError` at the next append |
| `SourceBuffer`s per source | 32 (Chromium: no limit up to 35 in the probe; swb's choice) | `QuotaExceededError` from `addSourceBuffer` (the specification's error for "cannot add more") |
| Tracks per init segment | one video and one audio track used; more tracks of a kind, or a kind the buffer's type does not name: append error | `error`, code 4 or 3 |
| Frames per `trun` | bounded by the box (each frame's fields must be in it) and at most 100,000 per `moof` | append error |
| Frames per track buffer | 1,000,000; each frame charged as its size plus 64 bytes (section 3) | `QuotaExceededError` from `appendBuffer` when the next append cannot fit after eviction; an append error when one `moof` passes it |
| Frames per append task | 100,000, then a continuation task (section 4) | not an error |
| Work per append task | 500,000 steps (each frame 32, and each GOP, frame or range that the track buffers visit 1): the task stops at the first frame boundary past it, then a continuation task (section 4). One frame costs at most a few steps per frame of its track buffer: about 4 million steps and 40 ms (release build) with 1,000,000 frames | not an error |
| Work per append | 1,000,000,000 steps over all its tasks, about 10 s of work at the slowest measured rate (125 million steps a second: overlaps that each recompute a range of 200,000 one-frame GOPs; 290 to 540 million for the other hostile cases). Departure: Chromium has no measured limit. Real streams take at most 1/800 of it (Mux's audio re-appended over the same times: 1.3 million steps) | append error |
| Ranges per track buffer | 4,096 (section 3): an insert that would add a range at or past the limit is refused. A `remove()` or an eviction may split ranges past it (each removal can add a range per hole that it makes, so the count is bounded by the frame count of the track buffer, 1,000,000); Chromium has no such limit and swb does not refuse a `remove()`. The work of a recompute after a removal is in the work limits above | append error (inserts only) |
| Bytes of the frames of one append | the sizes of the samples of a `moof` must add up to at most the payload of its `mdat` (checked at the `mdat` header; runs whose samples overlap are allowed while their sizes fit); each frame is checked against the quota plus 64 bytes per frame of the append; one parser call copies at most 8 MiB of frames before the coded frame processing charges them | append error |
| GOP span, frame duration | none: the lookups by time walk the shorter of two indexes (the GOPs by lowest time and by highest presentation time), and what they visit counts in the work limits, so a GOP with a huge span or a frame of `u32::MAX` ticks makes at most the append fail by the work per append | not limited |
| `SourceBuffer`s per document | 4,096 in a source (32 per source, section above; the count is of the buffers that are not removed) | `QuotaExceededError` from `addSourceBuffer` |
| `traf` per `moof`, `trun` per `traf` | at most the init segment's track count; at most 64 `trun` per `traf` | append error |
| Bytes of one `moof` | 16 MiB (Mux's are about 2 KB); the held bytes count against the quota meanwhile | append error |
| Box nesting | fixed depth: the reader reads known containers on fixed paths and skips other boxes whole (no recursion); at most 4 `stsd` entries read (the first one is used); the `esds` reader reads its 3 descriptors | none needed (nothing grows with the depth) |
| Bytes of one frame | 16 MiB (the packet bound of ADR 0047's pipeline) | append error |
| Frame size | ADR 0047 section 11 (16,384 px per side, 8192 x 4352 pixels in all), checked on the init segment's sample entry and on each decoded frame as today | append error at the init segment (code 4 before metadata); code 3 in the decoder |
| Time stamps | time scale above 0; `tfdt` and the sums of durations in ticks as 64-bit integers, the conversion to µs in `i128` (or checked arithmetic: an overflow is an append error); presentation times after the offset within ±2^53 µs, checked after the conversion (the page sees `f64` seconds, exact in that range) | append error |
| Decoder configuration | at most 64 KiB of `avcC` or AudioSpecificConfig | append error |
| Configurations per track buffer | at most 64 alive (the frames of older ones still in the buffer keep theirs); an init segment that would add a 65th: append error | append error |
| MediaSource URLs | as Blob URLs (`MAX_BLOB_URLS` of `file_api`) | `QuotaExceededError` from `createObjectURL` |

Every append error goes through the append error algorithm (section 2): no
panic, no unbounded allocation, the page keeps running. The hostile-page set
gets MSE cases in step 7 (the broken test segments, a `moof` that claims
4 GiB, appends past the quota in a loop, 100 buffers, a segment of 200,000
tiny frames, `timestampOffset` of ±1e300).

### 9. Text tracks (short)

- **State**: the records live in the bindings (`swb-web`:
  `text_tracks.rs`, with the active flags and the next boundary of each
  track in `cue_timeline.rs`), per media element: its `TextTrack` records
  (kind, label, language, id, mode, the cues with start, end and
  `pauseOnExit`, the active set). The objects (`TextTrack`, `TextTrackList`,
  `TextTrackCue`, `VTTCue`, `TextTrackCueList`) are binding objects that
  hold their records, as `MediaSource` holds an id; a `VTTCue` that is not in
  a track keeps its values in its record until `addCue`. The engine
  (`media/cues.rs`) gets only the media time of the next boundary of the
  enabled tracks of an element (the notes of steps 4a and 4b).
- **The WebVTT parser** is a module of `swb-web` (`webvtt.rs`):
  the file parser of the WebVTT specification with Chromium's measured
  departures (diagnosis 9.7: `align:middle`, the settings with an
  alignment ignored as a whole), and the cue text parser for
  `getCueAsHTML()`, which builds a `DocumentFragment` through the DOM. It
  runs on the page thread when a `<track>` load completes (2,000 cues
  measured; the storyboard has 36).
- **Loading**: a `<track>` whose track's mode becomes `hidden` or
  `showing` (by script, or by `default`) fetches its `src` through the
  page's loader with destination `track` and the CORS mode of the media
  element's `crossorigin` attribute (no attribute and another origin: an
  error, also with `Access-Control-Allow-Origin`, measured); the result is
  `load` or `error` at the element and `readyState` 2 or 3; `addtrack` and
  `change` on the list as measured.
- **Cue times on the media clock**: the active set changes at cue
  boundaries; the next boundary after the current media time (the
  smallest start or end of the cues of the `hidden` and `showing` tracks
  that is ahead) is one of the media due times of ADR 0047 section 9
  (`media_next_due`), so the GUI wakes for it and virtual time stops at it:
  `cuechange` on the track and `enter`/`exit` on the cues come within 50 ms
  of the boundary (Chromium: within 50 ms, not at the 4 Hz of
  `timeupdate`). A seek or a change of the cues runs the update once (one
  `cuechange`, `exit` events before `enter` events, in cue order).
  `pauseOnExit` pauses at the cue's end. `activeCues` reads the active set.
- **Limits** (the parser runs on the page thread): a WebVTT file of at
  most 4 MiB (read through the page's loader and its budget; larger:
  `error` at the `<track>`), at most 100,000 cues per track (more cues in
  a file are dropped with a `warn!`; an `addCue` past the limit throws
  `QuotaExceededError`), at most 64 KiB of text per cue (cut), at most 256
  text tracks per element (`addTextTrack` past it throws
  `QuotaExceededError`). The parse of one file runs in one task; step 4a
  measured it (18 to 26 ms for 4 MiB, about 75 ms for 16 MiB, the first
  plan) and set the limit at 4 MiB. Step 7 adds hostile cases for them.
- **Not in M15**: rendering of cues (`::cue`, the `showing` display), the
  native controls' captions menu, `VTTRegion`, in-band text tracks of
  media files and of MSE.

### 10. Fullscreen (short)

- **The fullscreen element** joins the top layer of ADR 0037
  (`Document`'s top layer, with its `::backdrop`): `requestFullscreen()`
  pushes it, `exitFullscreen()` pops one level (a stack: measured), and
  `fullscreenElement` is the top of the document's stack (for an element
  in a shadow tree, its shadow host; for an element in a frame, the
  frame's `iframe` in the parent document). The UA style of the
  specification for `:fullscreen` (fixed, inset 0, the viewport's size,
  `margin: 0`, `box-sizing: border-box`, `object-fit: contain`,
  `transform: none`, with `!important`), `html` with
  `overflow: hidden` while any element is fullscreen, `::backdrop` black;
  `:fullscreen` matches the element (the free state bit `FULLSCREEN` of
  `ElementState`); `:-webkit-full-screen` as an alias.
- **User activation**: a request needs transient activation and consumes
  it (measured); without it the promise rejects with `TypeError:
  Permissions check failed` and `fullscreenerror` fires. The other
  failures as measured (not connected, a bad `navigationUI`,
  `exitFullscreen()` when not fullscreen).
- **The promise and the events**: the promise resolves before
  `fullscreenchange`, which is one event dispatched at the element and
  bubbling to the document (measured order); `webkit` names for the
  `webkit` calls only; the change runs at the next rendering update.
- **The GUI** (winit): entering fullscreen hides swb's toolbar and calls
  the window's borderless fullscreen; leaving restores both. The viewport
  becomes the monitor's size, with a `resize` event. Escape while a
  document has a fullscreen element fully exits fullscreen and is not
  given to the page (today Escape stops the load); a fullscreen window that
  the user leaves through the desktop exits fullscreen in the page too.
- **Headless and tests**: as headless Chromium, the viewport does not
  change, `screen.width` and `screen.height` equal the viewport,
  `outerWidth` and `outerHeight` keep swb's values, `(display-mode:
  fullscreen)` matches, and Escape is a key of the page (measured: it does
  not exit). Tests leave fullscreen by `exitFullscreen()`, the player's
  button or `f`.
- **The native controls'** fullscreen button (ADR 0020) requests
  fullscreen for the video element with the click's activation (step 5).

### 11. Updates of ADR 0047 and ADR 0020

Both got an update section with this ADR's date (done in M15): ADR 0047
for the pipeline's second input (section 6), the two new C functions
(section 4 of 0047), the byte budget shared with the track buffers (section
5) and the per-frame size report; ADR 0020 for the element's MSE source, the
text tracks list and the fullscreen button of the native controls.

## Alternatives

- **B: a fresh libavformat demuxer per append.** No new parser in swb and
  no new C function. Rejected: FFmpeg's presentation times for Mux's video
  differ from Chromium's by 8.5 to 16.7 ms (spike 1), so hls.js's
  `timestampOffset` would not put the first frame at 0; it costs 30.8 ms
  per 20 MB append and 4.2 ms per 720p segment (decoding inside
  `avformat_find_stream_info`); it needs the whole `moof` and `mdat` before
  it gives a frame; it returns frames where Chromium waits (a `moof` that
  claims 16 MiB) and accepts what Chromium refuses (noise in the `mdat`);
  and the decisions of MSE (offsets, windows, gaps, the merge threshold)
  would still be swb's code on top of it.
- **libavformat on the init segment alone, for the decoder parameters.**
  Works (0.5 to 0.8 ms), but needs a demuxer handle per configuration,
  gives no color tags without frames, and A's parser reads the same bytes
  for nothing.
- **Coded frame processing on a pipeline thread** with the events posted
  back. Rejected for M15: the append costs at most 8 ms on the page thread
  for the stream's largest segment, a thread would need a second copy of the
  buffer state for the cheap reads and an order between threads for the
  tests. If a future target appends larger segments, the parser can move to
  a thread behind the same append entry (the entry then waits for it as
  pending work).
- **New extradata on the old decoder** at a rendition switch
  (`AV_PKT_DATA_NEW_EXTRADATA`). Same cost and result for H.264 (spike 2),
  but the thread count and the frame budget share stay those of the old
  size, and a codec change needs a new decoder anyway.
- **One segment as one allocation** in the track buffer (frames as slices
  of it). Saves the per-frame copy (6 ms at 20 MB), but a removal or an
  eviction of part of a segment keeps all of its bytes alive, which breaks
  the quota's meaning.
- **Answer `isTypeSupported` as Chromium for every type.** A page would
  then append Opus, FLAC, VP9, MPEG audio or MPEG-TS that swb's parser
  cannot read, and fail at the append instead of choosing a type that
  works.
- **Drop the GOP rule of the feed** (always read the current track
  buffer). An append over the range that the decoder is in would hand it
  frames of another GOP in the middle (a broken picture) or force a seek
  and a stall where Chromium plays on (diagnosis 3.9).

## Consequences

- swb parses the ISO BMFF byte stream itself (the spike's reader has 670
  lines without the checks of section 2 and without tests) and FFmpeg only
  decodes MSE data; the M14 demuxer path is unchanged for media files.
- `swb-media-ffi` gets two C functions and two `unsafe` blocks; `just
  media-asan` covers them with the MSE tests.
- The engine gets the MSE state and algorithms; `swb-media` the parser,
  track buffers and the feed; `swb-web` the three interfaces and an entry
  kind of the Blob URL store. Without the `media` feature the API exists
  and answers that nothing is supported.
- Appends run on the page thread: 6 to 8 ms for a 20 MB segment, which the
  frame budget of the GUI absorbs at 24 fps; larger appends cost more in
  proportion (at most the 150 MiB quota, about 50 ms).
- The track buffers count against the page's media byte budget (512 MiB):
  several large players on one page get `QuotaExceededError` sooner than
  in Chromium.
- Departures from Chromium, each in the backlog: `isTypeSupported` answers
  `false` for the byte streams swb cannot parse; no partial trim of audio
  frames at the append window start; edit lists and `base-data-offset`
  until step 3a's probe rows; `canConstructInDedicatedWorker` is `false`;
  32 buffers per source.
- Open for the steps: the exact audio quota constant (3a), the cost of the
  member reads (3a, 3c), the probe rows for edit lists and
  `base-data-offset` (3a).

## Implementation notes (M15 step 3a)

**Where the code is.** `swb_media::mse` (`crates/media/src/mse/`, every
build): `boxes.rs` (headers, children, a field reader), `init.rs` (the
initialization segment), `moof.rs` (the frame table), `parser.rs` (the
streaming segment parser), `track.rs` (a track buffer), `buffer.rs`
(`SourceBufferCore`: the segment parser loop, "initialization segment
received", coded frame processing, removal, eviction, the quota,
`buffered`), `mime.rs` (the type strings), `lease.rs` (the bytes on a
budget), `ranges.rs`. The engine: `engine/src/media/source.rs` (the records,
the commands, attaching and detaching, the tasks, what the element shows).
The bindings: `web/src/media_source.rs` and `idl/media-source.idl`. The
lease: `swb_net::MediaLease`.

**Decisions and departures from the sections above.**

- **The appended buffer is copied, not detached** (section 4 said Chromium
  detaches it): the probe row `append-events` reads `byteLength` 742 after
  the call, and the new row `append-a-view` shows that neither a view's
  buffer nor a `DataView`'s is detached. A buffer larger than the largest
  quota (150 MiB) is refused before the copy.
- **The parser** gives out each frame when its bytes are there, in the
  order of the frame table, and keeps only the bytes from the lowest offset
  of a frame not given out; `moov` and `moof` are held whole (at most 16
  MiB), the skipped boxes are skipped as their bytes come (a `free` box that
  claims 4 GiB holds nothing). The frames of the media segment in which an
  error comes are not buffered (measured: noise in the `mdat` of `v-1`
  buffers none of its 11 good frames; the truncated `mdat` buffers its 10
  complete frames and the next append fails): `Parsed::SegmentEnd` marks
  the segments that completed.
- **Edit lists apply** (new row `init-edit-list-and-mehd`: a `media_time`
  of 0.08 s gives `[0, 1]` for `v-0`): the empty edits before the first
  edit that shows media, minus its `media_time`, shift the frames
  (`TrackConfig::edit_shift_us`). A `mehd` gives the duration (5 s, read in
  `duration` after the metadata, as in Chromium).
- **`base-data-offset`** fails the append with Chromium's message ("Failure
  parsing MP4: TFHD base-data-offset not allowed by MSE. See ..."), for a
  base of 0 and of the `moof`'s length alike.
- **Times**: `timestampOffset`, the append window and `remove()` round to
  the nearest microsecond with halves up: -0.0800005 s keeps the first GOP
  of `v-0` in Chromium, -0.080001 s drops it (row `offset-just-below-zero`).
- **Audio frames across `appendWindowStart` are trimmed** (row
  `audio-window-and-overlap`: window 0.01 gives `[0.01, 1.003]`): the frame
  keeps its bytes, its `pts` is the window start and `Frame::trim_us` says
  how much the decoder drops (step 3b). An audio frame that starts inside
  an older one keeps the older one (`[0, 1.013]`, as section 3 said).
- **A muxed segment's tracks start their ranges together**: the range of
  the first frame of each track in a media segment starts at the lowest
  presentation time of the segment (`Frame::range_start`): Chromium's
  `buffered` of `av-0` is `[0, 1.019]` though its video starts at 0.08.
- **The gap that joins two ranges** is the largest frame duration of the
  track: 40 ms frames join a gap of 0.04 s and not 0.041 s, 21.3 ms audio
  frames 0.021 s and not 0.022 s, as in Chromium (rows
  `audio-window-and-overlap`). Mux's 540p video (durations 3753, 3754, 850
  and 6657 ticks at the end of each segment: the largest is 74 ms) joins
  gaps up to 0.1 s and not 0.15 s in Chromium (row
  `mux-merge-mixed-durations`); swb joins up to 74 ms. The rule behind
  Chromium's numbers is not known (backlog); with Mux's segments as they
  come the gap is 0.
- **`avc1` in `audio/mp4`** is not supported (row
  `video-codec-in-audio-type`); `mp4a` in `video/mp4` is.
- **The order of the events**: the element's metadata (`durationchange`,
  `resize`, `loadedmetadata`, `readyState` 1) comes in a task after the
  `updateend` of the append that completed the initialization segments
  (Chromium's `readyState` is 0 in the listeners of that `updateend`); a
  failure of the element after an append error or `endOfStream(error)`
  comes in a later task too (`video.error` is still null in the
  `updateend` listeners; then `sourceended`, `error`, and at
  `HAVE_NOTHING` the detach with `sourceclose`); a growth of the duration
  fires `durationchange` after `updateend`. `endOfStream()` without frames
  keeps the duration and fires `durationchange` anyway, and at
  `HAVE_NOTHING` without an initialization segment the element fails with
  code 4 (measured). The element's `duration` is the source's also before
  the metadata (Chromium: 36 right after `ms.duration = 36`, row
  `mux-append-order`). `progress` comes after an append that grew the
  element's `buffered` (none after a video segment while the audio buffer
  is empty), at most every 350 ms.
- **`URL.createObjectURL`** takes `any` in swb's IDL and converts it: a
  value that is neither a `Blob` nor a `MediaSource` throws Chromium's
  "parameter 1 is not of type 'Blob'." (probe `web-fetch` `blob-urls`; a
  union would name the union). The `on*` attributes of the new objects
  (`onsourceopen`, `onupdateend`, `onaddsourcebuffer`, `onaddtrack`, ...)
  are in the table of handler names with the class `Object`: no element
  has them as content attributes.
- **A load does not drop the events of Media Source Extensions**
  (`MediaTask::Mse` is delivered whatever the element's epoch).
- **Lifetime**: the document keeps a `MediaSource` wrapper while it has an
  object URL or is attached, and a `SourceBuffer` wrapper while it belongs
  to its source; a freed wrapper reports its id and the engine drops a
  closed source or a removed buffer. At most 65,536 source records per
  document (more stay closed) and 4,096 live `SourceBuffer` records.
- **Times that do not fit** (`appendWindowStart` or the start of
  `remove()` above about 9e12 s) are the end of time, not 0: every frame is
  dropped, a `remove()` removes nothing.
- **Frames as `Arc<FrameBytes>`** (not `Arc<[u8]>`): the bytes carry their
  charge on the lease and give it back when the last clone drops. The
  bytes of an append are taken from the lease at `appendBuffer` (the quota
  check); each frame takes its size plus 64 bytes when it is copied out,
  and the append's own reservation goes at its end. Two rules keep the
  charge past the quota by at most 64 bytes per frame of the append: the
  parser fails an append whose `moof` sizes add up to more than its `mdat`
  payload (overlapping samples cannot multiply the copies), and the coded
  frame processing fails the append when a frame would take the frames'
  bytes past the quota plus 64 bytes for each frame of the append so far
  (an `mdat` that claims more bytes than it has passes the first rule). The
  parser also stops a call after 8 MiB of frames, so that the frames that
  wait uncharged stay few.
- **The held bytes of the parser are on the lease** too (an incomplete
  `moof` of up to 16 MiB, or the kept bytes of an `mdat`): the lease grows
  and shrinks with them after each parser run and gives them back at
  `abort()`, a failed append and the drop of the buffer.
- **The track buffer's lookups**: a GOP keeps its lowest time and its
  highest presentation time, updated per frame (a cut recomputes them); a
  count of GOP spans gives the bound of the backward walk, which falls when
  the long GOP goes; the GOPs are indexed by lowest time and by highest
  presentation time, and a lookup counts both walks in step until one ends
  and then visits the GOPs of the shorter one, so that one GOP with a huge
  span does not make every lookup linear. A longer frame duration sweeps
  the ranges only when it reaches the smallest gap between two ranges (a
  lower bound is kept). Measured (release build, 40,000 frames in one GOP;
  20,000 key frames after a frame of a day): 546 and 668 ms before, 22 and
  20 ms after.
- **A work budget instead of more special cases** (sections 4 and 8): two
  reviews found quadratic paths one at a time (a GOP of 59 minutes next to
  dense key frames still took 29 s after a limit of 1 hour on the GOP
  span; overlaps that each recompute a large range; cuts of one frame at a
  time from a large GOP). The track buffers count their steps, and an
  append task stops at a frame boundary past 500,000 steps, an append
  fails past 1,000,000,000. The limit on the GOP span is gone. Measured
  (release build): the worst case of one frame, a recompute over 1,000,000
  one-frame GOPs, 4 million steps in 35 to 38 ms; the hostile cases at the
  cap: 200,000 one-frame GOPs and 50,000 overlaps 8.0 s (125 million steps
  a second), cuts of one frame from a GOP of 50,000 frames 1.9 s, a GOP of
  half a day and 3 x 80,000 key frames 3.4 s, all with tasks of at most 15
  ms; a GOP of 59 minutes and 3 x 20,000 key frames completes in 0.8
  billion steps and 2.3 s. Real streams: Mux's renditions in order and
  then another rendition over the same times at most 6,500 steps per
  append, Mux's audio re-appended over the same times 1.3 million, the
  test streams at most 42,000.
- **Eviction in batches**: `prepare_append` chooses the fewest GOPs from
  the start of the lead track that free what the quota needs (never the
  GOP that ends after the playhead; in a muxed buffer the audio GOPs that
  start before the end of those GOPs count, a lower bound), cuts them and
  the audio frames before their end, and recomputes the ranges once per
  track. When the page's budget still refuses the bytes, the next batch
  frees the size of the append again; at most 4 batches. The cost is
  linear in the evicted frames: 200,000 one-frame GOPs in 39 ms (before:
  one recompute of the whole range per GOP).
- **Eviction leads with the video track unless it has no GOP** (a muxed
  buffer that got only audio segments): then the audio track leads.
- **The quota in `SourceBufferInfo`**: an append larger than the buffer's
  own quota is refused before the copy (the audio quota, not only 150
  MiB).
- **The quotas**: 150 MiB for a buffer whose type names a video codec
  (Chromium's 50 appends of `quota-video-bytes` fit); 11,830,000 bytes for
  an audio-only buffer: with the noise stream's 690-byte frames, the 64
  bytes of overhead add 9 %, and any value from 11,812,663 to 11,847,999
  gives Chromium's 334 appends (`the_quotas_give_chromiums_counts`).
- **The cheap reads** (`currentTime`, `paused`, `buffered`) build no
  `MediaInfo`; they process the DOM changes as `media_state` does
  (without changes it is a check of the journal's generation). A first
  version scanned the journal for changes that touch the element instead:
  with a DOM change between two reads that cost 45 to 106 µs a read (the
  journal grows), against 1.5 µs with the processing.
- **Text tracks**: an empty `textTracks` made the hero of videojs.org fail
  to render (`Cannot read properties of undefined (reading 'mode')`: the
  player sets `track.track.mode` once `textTracks` exists). So step 3a has
  `HTMLTrackElement.track` and the list holds the `TextTrack` of each
  `track` child, with `kind`, `label`, `language`, `id` and a stored
  `mode`; no loading, cues or events (step 4).

**Probe rows** (new, three equal Chromium runs each): in `mse-buffers.json`
`init-edit-list-and-mehd`, `base-data-offset`, `append-a-view`,
`audio-window-and-overlap` (window start, inside, audio gaps 0.02 to 0.03 s,
video gaps 0.04 to 0.08 s), `video-codec-in-audio-type`,
`offset-just-below-zero`; in `mse-real.json` (local files)
`mux-merge-mixed-durations` and `mux-append-order`.
`crates/engine/tests/media_source.rs` runs every case of `mse-support`,
`mse-lifecycle`, `mse-buffers`, `mse-quota` (local streams) and `mse-real`
(local fixtures) against Chromium's data with the departures listed there:
the types without a parser, workers and other absent members, 32 buffers,
the evaluation's serialization time, the Mux gap, and what playback gives
(`readyState` 4, `loadeddata`, `canplay`; step 3b). Two cases are skipped:
`eviction-after-current-time` (nine 150 MiB buffers in one page pass the
page's 512 MiB budget; the rule is tested in `swb_media::mse`) and
`mux-storyboard-track` (step 4). Every case of `mse-playback.json` needs
playback (step 3b).

**Numbers** (release build, the development machine): a read of
`currentTime` or `paused` 0.15 µs, `buffered` with 3 ranges 0.6 µs; with a
DOM change between two reads 2.1 to 3.3 µs (the change itself 0.6 µs). On
`fixtures/js/videojs-player` (JavaScript on, media build, 10 s) hls.js
attaches the source, appends both init segments and the first segments,
and the element waits at `readyState` 1 with `duration` 35.95, 960 x 540
and `buffered` `[0, 3.962]` (hls.js's offset puts the first frame at 0):
playback is step 3b.

**For step 3b.** `SourceBufferCore::store()` is the
`Arc<Mutex<TrackStore>>` of section 6; `TrackBuffer` keeps GOPs in a map by
their lowest presentation time (`frames()` iterates them; a GOP starts with
its random access point), `Frame::config` names the decoder configuration
(`TrackBuffer::config`), `Frame::trim_us` the audio to drop. The element's
`readyState` above 1 and the events of the first data are not set
anywhere yet.

## Implementation notes (M15 step 3b1)

Playback from the track buffers with one decoder configuration per track.

**Where the code is.** `swb-media-ffi`: `swb_decoder_open_config` and
`swb_packet_new` (`csrc/ffmpeg.c`), `Decoder::from_config` and
`Packet::from_bytes` (`src/ffmpeg/mod.rs`). `swb_media`: `feed.rs` (the
packet feed: `Feed`, `FeedSource`, the GOP rule), `decode.rs` (`Input`:
`Demux` or `Feed`; the decoders from configuration bytes; `Packet::from_frame`;
the metadata of a source), `mse/signal.rs` (`FeedSignal`, `FeedHandle`),
`mse/track.rs` (`gop_at`, `gop_after`, `snapshot`), `pipeline/`
(`Pipeline::open_feed`, `set_feed_ended`, `set_duration`;
`State::stalled_on_feed`, `State::video_starved`, `Pipeline::feed_stop`). The
engine: `media/source.rs` (`mse_start_feed`, the duration and the end of the
stream for the pipeline, the failure), `backend.rs` (`Fetch::start_feed`),
`step.rs` and `playback.rs` (the notes of a source's pipeline),
`page/completions.rs` (the hold of the network completions).

**Decisions and departures from section 6.**

- **Times in microseconds.** The packets and the decoders of a source use the
  time base 1/1,000,000 (the time scale argument of both C functions), not the
  track's time scale: the track buffers hold microseconds, and a conversion
  back to ticks could be off by a tick. The frames and samples equal the
  demuxer path's (unit test `decoders_from_configuration_give_the_frames_of_the_demuxer`:
  `v`, `vb`, `av` video pixels and times with one color conversion, `a` and
  `av` samples). `swb_packet_new` refuses an empty packet (it would drain the
  decoder): the feed skips empty frames.
- **The wait.** The feed waits on its pipeline's condition variable (not on
  one of the track store: a condition variable has one mutex). The track
  buffers' `FeedSignal` calls the feed's waker after each append task, removal
  and eviction; the waker raises a change count under the pipeline's lock and
  notifies. The feed reads the count before it looks into the track buffers
  and waits only while it is the same, so no change is lost; the predicate also
  has the run (stop, suspend, close), a seek, `endOfStream()` and room in the
  ring. Lock order: the track store's mutex is never held while a waker runs,
  and the feed never holds the pipeline's lock while it takes the store's.
- **Interleaving.** The feed gives the frames of the two tracks in decode-time
  order; a track that waits does not hold the other back. A video that has run
  out of data (`State::video_starved`) ends the decoded data as the audio's end
  does, so the clock stops there too.
- **Where playback stops.** At the end of the data (and before a gap) the
  clock stops when the last decoded frame shows, not at its end: Chromium's
  `waiting` came at 0.96 s with frames to 1.04 s decoded (rows
  `stall-and-resume`, `play-over-gap`, `gap-tolerance`). FFmpeg's H.264 decoder
  holds the test stream's last two frames back without a drain (B-frames). The
  stop is a due time of the pipeline (1 µs past the last frame's start), so a
  page timer at a later time sees the underrun in virtual time.
- **The GOP rule** as section 6 says, with three bounds: the GOP after a GOP is
  the first, of at most 64 GOPs after it in the map, whose random access point
  is at or after the GOP's end less half the largest frame duration (Mux's 540p
  segments end 14 µs after the next one starts); it follows when its lowest
  time (in a muxed buffer the start of its segment) is within the largest
  frame duration of the end, else the feed waits as before a gap; a copy takes
  at most 4,096 frames (a larger GOP is copied in parts from the live GOP). A
  lookup is O(log n) plus at most 64 GOPs under the store's lock.
- **The place in a GOP is a frame number, not an index** (review fix). Each
  frame gets `Frame::seq` when it enters its track buffer (strictly
  increasing per buffer, from 1). The frames of a GOP are in increasing `seq`
  order: a frame joins only at the end of its GOP, and a cut removes frames
  from the end (`split_off`). `snapshot(key, after_seq, limit)` finds the first
  newer frame by binary search and clones at most `limit` frames. When the
  copy is used up, the feed looks at the live GOP again after the `seq` of the
  last frame it gave out, also after the first copy. A GOP that grows (a
  second `moof`, an append task that ended in the middle of the GOP) is fed
  whole; a cut between two parts of a GOP of more than 4,096 frames repeats and
  skips no frame. With no newer frame, the feed goes to the next GOP only when
  a later GOP exists or the source ended; otherwise it waits for the next
  append. A GOP that is gone goes to the lookup of the next GOP. One
  exception: a GOP whose key changes between two parts (a later append lowers
  its start time, so `put_gop` gives it another key) is lost to the feed, and
  the feed goes on with the next GOP: a hostile page gets a bad picture (no
  panic, no hang).
- **Held network completions count as work** (review fix):
  `Page::is_idle` and `is_fully_loaded` are false while a completion waits in
  `held.for_media` (`has_media_held`); the next pump releases it when the
  source's pipeline has settled. (No engine test: the case is a race between
  the decode thread and the page loop.)
- **The signal's cap is an error** (review fix): `FeedSignal::subscribe`
  drops the wakers of closed pipelines first; if 16 live ones remain it
  fails (`TooManyFeeds`) and `Pipeline::open_feed` queues a `Decode`
  failure (`MEDIA_ERR_DECODE`).
- **Seeks and the start.** A seek (and the start) looks up the GOP at or
  before the target that reaches past it, else the first GOP within the
  largest frame duration after it; at position 0 within 1 s (the start rule).
  New row `seek-before-range`: a seek to 0 with data from 0.08 s ends; with
  data from 5.9 s seeks to 5, 5.5 and 5.8 s wait (`seeking`, `readyState` 1,
  `play()` pending with `waiting`), 5.88 s ends and plays. So the 1 s rule is
  the start's only; elsewhere a gap of one frame duration. A frame at the
  target ends the seek without a later frame (`SeekFilter`; also for files,
  where it changes only when the seek ends). Extended row
  `ready-state-near-buffer-end`: Chromium ends the seek at 2.0 s and waits from
  2.01 to 2.08 s; swb waits at 2.0 s too, as its decoder holds the frame at 2.0
  s back (a departure in the test).
- **Colors.** The `colr` box gives the stream's tags, else the frame's; an
  untagged stream converts with BT.709 at every size in a source: Chromium
  shows the untagged 320 x 240 test stream with BT.709 colors in a
  `MediaSource` (row `frames-at-paused-times`, within 3 levels) and with BT.601
  as a file (ADR 0047 section 9). This measurement replaces the untagged rule
  of section 6 for sources.
- **`readyState` and the events** come from the pipeline's notes, as for files
  (`loadeddata`, `canplay`, `canplaythrough` at the first data; `waiting` and
  `readyState` 2 at an underrun; the end of a seek). A source's resume after an
  underrun fires `canplay`, `playing`, `canplaythrough` (measured). The
  `progress` of an append that brings the data that playback waits for comes
  after those events (`mux-append-order`); it is held until they come or the
  pipeline settles without them.
- **Virtual time.** While a source's pipeline decodes an append (pending work,
  notes, a held `progress`), the page keeps the network completions that
  arrive and delivers them in order afterwards (`HeldCompletions::for_media`).
  Without it the order of `loadeddata` and the page's next fetch depended on
  the speed of the threads. Chromium's order depends on its timing: in
  `play-to-end-muxed` its first-data events came after the last append and
  `endOfStream()` (a departure in the test); in the other rows before the next
  append, as in swb.
- **Failures.** A failure of the element (an append error, `endOfStream` with
  an error) closes the pipeline and keeps `readyState` and the position
  (Chromium: `readyState` 1 after `endOfStream("decode")` right after an
  append). A pipeline that cannot open (a configuration that FFmpeg refuses)
  fails the element with code 3.
- **Places.** An idle source pipeline (paused, `readyState` 4, nothing to
  decode) suspends at once when another pipeline waits for a place: the probe
  rows make up to 17 players per page. A suspended source pipeline keeps the
  track buffers and opens again at `play()` or a seek.
- **One configuration per track** (step 3b1): the decoders come from each
  track's current configuration at the open; a frame of another configuration
  stops the feed of its track with a `warn!` until a seek. Step 3b2 replaces
  this.
- **`activeSourceBuffers`** are read when the pipeline starts (with the
  metadata). A removal of an active buffer does not restart the feed: it waits
  on the removed buffer (backlog); the bytes of its copy stay charged until it
  has fed them.

**Limits** (section 8, new rows): a GOP copy of at most 4,096 frames and one
copy per track, charged to the page's budget until it goes
(`the_feeds_copy_stays_charged_until_it_goes`, `the_feed_lookups_are_bounded`);
the walk of at most 64 GOPs; a configuration of 1 to 64 KiB, a packet of 1
byte to 16 MiB, a time scale above 0, at most 64 threads, in C and in Rust
(`decoders_from_configuration_check_their_arguments`,
`hostile_configurations_and_packets_fail_cleanly`).

**Tests.** `swb-media-ffi/tests/boundary.rs` (the arguments, hostile
configurations and packets); `swb_media` unit tests (the decoders against the
demuxer, the lookups); `swb-media/tests/feed.rs` (the feed's frames and samples
against the demuxer path, waits and appends in virtual and real time, a gap,
the GOP rule with an append over the started GOP, a close while waiting, a
removal under the feed, seeks near the end, a reopen after the drain, the copy's
charge); `engine/tests/media_source.rs` (every case of `mse-playback.json` but
the two of step 3b2, with the departures listed there, `frames_at_paused_times`
without `requestVideoFrameCallback`; the other files' rows of `readyState` 4,
`loadeddata`, `canplay`, `canplaythrough` now compare as they are).

## Implementation notes (M15 step 3b2)

Configuration changes while playing: a new decoder at a new initialization
segment, `resize` at the first frame of a new size, `changeType`, the
rendition switch of hls.js.

**Where the code is.** `swb_media::mse::track` (`set_config` keeps the id of
an equal configuration; `GopSnapshot::configs`), `mse::buffer`
(`init_received`), `feed.rs` (`TrackRead::Config`, `FeedRead::Config`,
`Feed::config_applied`, `same_decoder`), `pipeline/demux.rs`
(`switch_config`, `wait_video_switch`), `pipeline/backlog.rs` (the audio
backlog, `AudioItem::Config`), `pipeline/video.rs` (`VideoItem::Decoder`: `switch`,
`replace`), `pipeline/shared.rs` (`State::video_switching`,
`DemuxWait::Switch`, `PacketQueue::clear_for_seek`,
`QueuedFrame::natural_size`), `pipeline/update.rs` (`Report::Resize`),
`decode.rs` (`VideoDecoder::natural_size`, `AudioDecoder::hand_over`). The
engine: `media/source.rs` (`mse_resize`), `backend.rs` and `step.rs`
(`Note::Resize`).

**Decisions and departures from section 6.**

- **One id per configuration.** `TrackBuffer::set_config` looks for an
  alive configuration with the same bytes, sample entry and time scale (at
  most 64 entries of at most 64 KiB) and makes it the current one; so A, B,
  A gives A's frames one id (hls.js appends the 720p init segment again
  after a 540p one). The feed compares the bytes too (`same_decoder`: the
  configuration bytes and the sample entry; not the time scale, as the
  packets are in microseconds): another id with the same bytes keeps the
  decoder.
- **Every initialization segment needs a random access point next** (MSE
  "initialization segment received", the step that sets the need random
  access point flag of each track buffer,
  <https://w3c.github.io/media-source/#sourcebuffer-init-segment-received>;
  step 3a set the flag at the first one only). So a GOP never mixes two configurations, and the frame at
  which the feed switches is a random access point.
- **The copy of a GOP holds its configurations** (`GopSnapshot::configs`):
  the GOP rule plays frames after they left the track buffer, and their
  configuration may have gone with them. A frame whose configuration is
  known neither there nor in the track buffer is dropped with a `warn!`
  (it cannot happen with the rules above).
- **The order.** The feed gives `Config` before the first frame of a new
  configuration, until the pipeline calls `config_applied` (a seek or the end
  of the run before that: the feed gives it again if the frame after the seek
  needs it). Video: the demux thread waits until the video thread has ended
  the last switch (`DemuxWait::Switch`; blocked on the owner only when the
  video thread waits for room in the frame queue), opens the decoder (the
  threads of its size) and queues it (`VideoItem::Decoder`); the video thread
  drains the old decoder (its frames are converted by it and queued), drops
  it and goes on with the new one. Audio: the configuration goes into the
  backlog after the old configuration's packets; at it the decoder drains
  (its samples and the resampler's tail go into the ring), then a decoder of
  the new configuration replaces it and takes over the start of a seek that
  is not reached yet. The configuration's bytes count against the backlog's
  byte limit (`backlog_bytes`), so many distinct configurations stay within
  it. The samples in the ring play on; the ring's placement
  of chunks by time (silence for a small gap, a cut for an overlap) joins the
  two decoders' samples.
- **Seeks and reopening during a switch.** A seek keeps a queued decoder in
  the packet queue (`clear_for_seek`): the feed has applied its configuration.
  The queue's `clear` and `clear_for_seek` give the removed items back, and
  the callers drop them after the state lock (a queued decoder joins FFmpeg
  threads when it drops).
  The video thread skips the drain when a seek came meanwhile. For audio, the
  last configuration in the backlog (or the one whose drain runs) replaces the
  decoder at once at a seek, and the one whose drain runs at a reopen.
- **The first decoder** comes from the track's current configuration at the
  open (as in step 3b1), which is the last init segment's: when the first
  frames have another one (hls.js appended the next rendition's init segment
  before playback started), the first frame switches at once. One decoder
  open more; not worth a lookup at the open.
- **`resize`.** A media source's video decoder gives each frame its natural
  size (the frame's size with the `pasp` of its sample entry); the pipeline
  reports `Report::Resize` when the frame that becomes current has another
  size than the one before (the first frame reports its size too). The
  engine sets `videoWidth`, `videoHeight` and the size that layout uses, and
  fires `resize`, when the size differs from the element's (the first size
  came from the init segment at `loadedmetadata`). Files report no size per
  frame: their size comes with the metadata (a stream whose size changes in
  a file is not handled; backlog).
- **The frame budget.** The reservation grows at the first converted frame of
  a larger size (`fit_frame_size`, M14 feature 10a), and does not shrink after
  a switch to a smaller size (backlog).
- **Errors.** A decoder that FFmpeg refuses at the open of a switch fails the
  run as `Unsupported`; parameter sets that FFmpeg opens but cannot decode fail
  at the first packet as `Decode`. The engine reports both as code 3, as at the
  open (`mse_pipeline_failed`).

**Limits** (section 8, new rows): a configuration change costs one drain and
one decoder open; a track has at most two decoders alive (the one that drains
and the next: the demux thread opens a video decoder only after the video
thread dropped the one before; the audio decoder is replaced after its drain).
A page that alternates two configurations at every frame (one-frame GOPs)
gets a decoder per frame and nothing more:
`alternating_configurations_cost_a_decoder_per_frame` (200 frames of 320 x
240 and 480 x 360, optimized test build) takes 1.06 ms per frame against 0.65
ms with one configuration; the C side's leaks are `media-asan`'s.

**Numbers** (the development machine): the time of a configuration change,
from the open of the decoder to its first frame (Mux's renditions,
`decode::tests::the_time_of_a_configuration_change`): 720p 8.6 ms (open 0.7
ms, first frame after 9 packets), 2160p 55 ms (open 0.6 ms, 8 threads); the
queue of decoded frames (250 ms at 24 fps) covers both. On
`fixtures/js/videojs-player` (JavaScript on, media build, headless, virtual
time, a click on play after a settle of 10 s) the hero plays through hls.js's
switch from 540p to 720p: `resize` to 1280 x 720 at 3.962 s (Chromium: 3.99
s, diagnosis 3.9), `currentTime` 10.0 after 10 s, `ended` at 35.925 s, no
`waiting`; peak RSS 644 MiB.

**Tests.** `swb_media` unit tests: `the_same_init_segment_again_keeps_its_configuration`,
`a_later_init_segment_needs_a_random_access_point`. `swb-media/tests/feed_switch.rs`:
A, B, A with the test streams (every frame equal to a feed of each stream alone,
the sizes, the `Resize` reports, two switches), the same init segment again (no
switch, video and audio), the hostile alternation, a refused configuration, and
the rendition switch of diagnosis 3.9 with Mux's segments (local fixture; either
GOP at 4 s, no frame lost, sizes change only at GOP boundaries, the audio group
change without a gap). `engine/tests/media_source.rs`:
`mse_playback_matches_chromium` runs `resize-on-new-init` and
`resize-with-change-type` too, with no departure.

## Implementation notes (M15 step 3c)

hls.js on the videojs.org page: the player log of the hero in Chromium and
in swb, `XMLHttpRequest` for the segments, the quality menu, the first view,
the costs on the page thread, and a pass/fail test.

**Where the code is.** `crates/swb/src/init_script.rs` (`--init-script`) and
`crates/automation/src/init_script.rs` (the insertion into the document's
bytes, shared with the automation tests),
`media/src/feed.rs` (`Pos::After`, the restart in a replaced GOP),
`web/src/runtime.rs` and `engine/src/media/source.rs` (the `task-time` log),
`tools/player/swb_run.py` and `plog.py` (`expect`, `data`),
`crates/automation/tests/videojs_player.rs` and its `data/`, the commands in
`docs/testing.md` "The videojs.org player".

**The logs.** Chromium (three runs of `idle`, `play-end` and `quality`; the
runs agree in calls and events except for the cue changes of the storyboard
and, at the third menu choice, the playhead of the click) and swb (media
build, JavaScript on, the replay of `fixtures/js/videojs-player`, the same
log script before the page's scripts, virtual and real time) give the same
calls on `MediaSource` and `SourceBuffer` (appends by size and order,
`timestampOffset`, `remove`, `endOfStream`, `duration`), the same events of
the element in order with the same sizes, and the same `resize` playheads
(3.96 s against 3.94 to 3.99 s, 11.97, 19.98, 27.99) in all three
scenarios when the clicks of the menu come at the same playheads. Differences
that remain, each with its reason:

- The text tracks (step 4): no `addtrack`, `change` and `load` events of the
  storyboard track, no `VTTCue` constructor calls of hls.js's feature test,
  and swb's player sets the track `mode` to `hidden` and back to `disabled`
  where Chromium sets `hidden` once.
- Fullscreen and picture-in-picture (step 5): the skin makes two more probe
  `video` elements and the hero has no two buttons (the controls row: the
  time slider is 937 px wide against 865 px).
- `MediaSource.isTypeSupported("audio/mpeg")` is false (backlog of step 2).
- An append completes at the page time of its call (section 4): `update`
  comes at once, in Chromium 4 to 60 ms later, and the two buffers' first
  `update` events come in the order of the calls (Chromium: the smaller
  append first); `buffered` at `loadedmetadata` is `[0, 3.962]` (Chromium's
  `[0, 0.709]`: the video append is still running).
- The order of an event and of an append call that is not an order of the
  API: `loadeddata`, `canplay` and `canplaythrough` come before the append of
  the audio group's init segment in virtual time (the first frame is decoded
  during the page's task) and after it in Chromium (the first frame takes 23
  ms); `endOfStream()` comes before the last video `update`.
- After the choice of 360p Chromium appends the first segment of the audio
  rendition (51,283 bytes, 0 to 3.97 s) before the segments ahead of the
  playhead; swb does not. The audio playlist arrives while the `remove()`
  calls run: Chromium finishes a `remove()` of an ended source 37 ms after
  the call (the source reopens through the demuxer), swb in the task of the
  call, and with the buffer still full hls.js takes its start position 0 as the
  load position. The segment plays nothing (the playhead is at 15 s). The
  test lists it as its one departure.
- The element's size when hls.js caps the level to the player's size
  (`1168.2 x 148.5` in Chromium, during the hero's reveal animation, and
  `1180 x 150` in swb): the same level is chosen.

**`XMLHttpRequest`.** hls.js reads `readyState`, `status`, `statusText`,
`response`, `responseURL`, `responseType`, `getAllResponseHeaders()`,
`getResponseHeader()`, `onreadystatechange`, `onprogress` (`loaded`,
`total`, `lengthComputable`), `abort()`, `setRequestHeader` (for `Range`
only on a byte-range playlist) and `timeout` through its own timer; all were
there (M8). The 2160p segments (19.8 and 16.5 MB, cross-origin `GET`, no
`Range`) arrive and play in the quality scenario; no change was needed. The
bytes of a body: in flight they count against the document's API budget of
256 MiB outside the heap (`API_BUDGET`, ADR 0028 section 16) and return when
the response reaches the heap; in the state of the request they count against
the document's heap of 256 MiB (`HEAP_LIMIT`), and the first read of `response`
clones them into the `ArrayBuffer` (a copy that costs about as much as the one of
`appendBuffer`, 6 to 8 ms for 20 MB), so a
20 MB segment is in the heap twice until the request is collected; `open()`
and a lost reference give them back. Moving the bytes into the `ArrayBuffer`
instead (no copy, one hold) lowers the peak resident memory of the quality
scenario from 997 to 869 MiB and of `play-end` from 633 to 534 MiB, but
`xhr-handlers-of-unreferenced-requests-js-on` (30 responses of 60 MiB that the
page does not keep) then ends at the heap limit: the heap grew to 289 MiB
between two safepoints, because the trigger of a collection (80 % of the limit
with 10 % allocated) does not fire before a charge of 60 MiB crosses the limit,
and a small allocation that checks the room without collecting
(`Heap::check_room`) ended the script. Not kept: the fix is a collection after
a large charge (backlog). An
`appendBuffer` of a 20 MB `Uint8Array` copies the bytes twice and no more:
the snapshot of the view's bytes that the call takes (the page may change
its buffer; section 4), and the copy of each frame out of the segment into
its own `Arc` (section 4; the parser hands that vector on, the track buffer
does not copy it again). The cost is
7.7 ms and 5.9 ms for the 19.8 and the 16.5 MB segment in the call and 5.8 and
4.0 ms in the append task. The live heap of the page with the 2160p segments
is 100 MiB at its largest after a collection, the peak resident memory 997 MiB
for the quality scenario (with the 2160p choice) and 633 MiB for `play-end`
(720p; the budget of the diagnosis: 600 MiB above the idle page for 720p).

**A stall that only real time showed.** The first runs of the quality
scenario in real time stalled at the choice of 2160p in 2 of 3 runs (the
playhead stopped at 28.78 s with `readyState` 2 for the rest of the run,
and no error), while the virtual-time runs and the test passed. The removal
at the choice cut the 360p GOP at 28.862 s; the feed copied that GOP (it
finishes the GOP it has started, section 6) before the 2160p segment came;
the append then replaced the GOP with one that starts at the same time (the
renditions' first frames differ by microseconds), and `gop_after` passes
over GOPs that start inside the GOP before (section 6), so the next GOP,
after a gap of 3 s, was beyond reach: the feed waited for data that was
already there. Fix: when no GOP follows, the feed restarts in a GOP that
starts before `end` and reaches past it (what a seek to `end` would find),
from its random access point (`feed::tests::a_gop_that_replaces_the_cut_gop_the_feed_was_in_plays`
fails without the change). Each restart reaches past the earlier `end`, so
a track restarts at most once per GOP.

The frames before `end` were given out already, so no frame time before
`end` reaches the output again (review of step 3c, findings 1 and 2).
Video: the feed gives the packets from the random access point (the decoder
needs them) and, once, `FeedRead::Replay { before: end }` ahead of the first
one. The video thread (`VideoItem::Replay`) drains the decoder, so that the
frames of the packets before the restart come out and are not taken for
replayed ones, flushes it, and drops the decoded frames that start before
`end` (the first frame at `end` or later ends the drop). Without it a paused
video showed an older frame (the last replayed frame at or before the
playhead); while playing the late rule dropped them. Audio: each frame is its
own GOP and nothing drops audio by time, so the feed itself drops the
frames that end at or before `end` and trims the frame that straddles `end`
to start there (the `trim_us` of the append window: the packet keeps the
whole frame and the decoder drops the samples before `end`). Trimming plays
the rest of the straddling frame and leaves no gap of up to one frame; a drop
would leave one. Tests: `feed::tests::audio_after_a_restart_plays_each_time_once`
(another frame alignment and a `timestampOffset`), `a_loop_of_restarts_gives_out_each_time_once`
(40 removals and appends: three frames each, each time once, no gap),
`a_video_restart_is_announced_once` (20 restarts of a growing GOP) and the
pipeline test `tests/feed.rs` `a_restart_does_not_show_the_frames_again` (the
paused current frame stays). A GOP that survives a cut with only its first
frames (an append that overlaps its later frames) is not this case: `gop_after`
finds the new GOP at once (the half frame rule), as before.

Four real-time runs after the fix: no
stall. A real-time run of the quality scenario plays 360p to 31.99 s in some
runs instead of 2160p from 27.99 s (the feed had copied the 360p GOP before
the removal): the same rule as the 48 ms case of section 6, and Chromium's
choice depends on its read-ahead in the same way.

**Costs on the page thread** (release media build, headless, real time,
the hero at 1280 x 800, this machine; the log `task-time`, the ignored test
`the_costs_of_the_hero_on_the_page_thread`, three runs where noted; the
budgets of diagnosis 6):

| What | swb | Budget | Chromium |
|---|---|---|---|
| navigation to `canplay` | 419 to 429 ms | 1.5 s | 412 to 458 ms |
| navigation to the first `isTypeSupported` (hls.js is up) | 212 to 218 ms | | 283 ms |
| the `adapter` module (600 KB), parse and compile in its fetch task | 35 to 42 ms (4 runs) | | |
| evaluation of its graph, the largest task after it (hydration, `new Hls`) | 37 to 45 ms | | |
| an XHR completion task (hls.js's `onreadystatechange`, the transmux request) | mean 0.7 ms (80 tasks), 14 ms the first | | |
| the `appendBuffer` call and the append task, a 2.7 MB video segment | 0.1 to 0.4 ms and 0.3 to 0.8 ms | | 32 to 47 ms for 20 MB |
| the same for the 19.8 MB segment | 7.7 ms and 5.8 ms | | |
| the page thread for the 8 pairs of segments of `play-end` | about 40 ms of tasks in 140 ms (hls.js's work 2.5 ms a segment) | 3 s | 950 ms |
| a read of `currentTime`, `paused` | 49 to 54 and 51 to 57 ns (the loop's own call, 41 ns, is taken off) | 2 µs | |
| a read of `readyState`, `buffered.length`, `buffered.end(0)` | 264 to 268, 520 to 525 and 340 to 359 ns | 5 µs | |
| the reads of a `play-end` run (3,700 `currentTime`, 3,400 `paused`, 1,550 `readyState`, 600 `buffered`, 190 of the buffers') | under 2 ms | | |
| click on play to the first frame shown | 68 to 74 ms | 300 ms | 31 ms (135) |
| 20 s at 720p | 476 shown, 4 dropped, 480 decoded and due | no dropped frame | 479 / 0 |

The page itself costs more than the media: during playback its 60 Hz frame
callbacks (3.1 ms in the mean, 1.7 ms of resize observations after each) take
a quarter of the page thread. The 4 dropped frames are one in 4.7 s: a full
garbage collection of the page's heap pauses the page thread for 20 to 25
ms (100 MiB live, about 400,000 objects; a collection costs 21 ms for
400,000 small objects and 0.1 ms for 100 MiB of `ArrayBuffer`s, measured
with a test that is not kept), at the page's garbage of 21 MB a second; a pause of
20 ms in a frame period of 17 ms delays a 24 fps frame past its time. Fixing it needs an incremental
or generational collector, or less garbage per frame: backlog.

## Implementation notes (M15 step 4a)

The WebVTT parser, the text track objects and the loading of `track`
elements (section 9), compared with Chromium on `vtt-tracks.json` (nine of
its thirteen cases; the four of cue times on the media clock are step 4b).

**Where the code is.** `crates/web/src/webvtt.rs` (the parser, no DOM),
`crates/web/src/text_tracks.rs` (the objects, `sync`, the loading, the
tasks), the IDL in `crates/web/idl/html.idl` (`TextTrackList`, `TextTrack`,
`TextTrackCueList`, `TextTrackCue`, `VTTCue`, `TrackEvent`,
`HTMLTrackElement.readyState` and its constants,
`HTMLMediaElement.addTextTrack`), `TrackEvent` in `events/misc.rs`,
`MediaTask::SyncTracks` (`engine/src/media/`, `document/changes.rs`),
`Destination::Track` in `swb-net`, and the tests in
`crates/engine/tests/vtt_tracks.rs` and `crates/web/src/webvtt/tests.rs`.

**Departures from section 9, each with its reason.**

- *The records are in the bindings, not in the engine.* A `TextTrack`
  record is an `Rc` cell in the document's state (`TextTracks`) that its
  wrapper holds too; a `VTTCue` record is an `Rc` cell that the wrapper and
  the track's list hold, so `addCue` moves a cue between tracks without a
  copy, and the cues of a loaded file get a wrapper when a script first reads
  them. The Blob URLs (a `<track src=blob:>` is how the probe feeds the
  parser), the cue objects, the events and the fetch (`fetch::start_request`
  with `start_api_fetch`: the budgets, the host limits, the CORS check) are
  all in the bindings; with the records in the engine every read of a cue
  would be a call through `EngineHost`. The parser is in `swb-web` too
  (`webvtt.rs`, not `swb-engine`'s `media/webvtt.rs`): `getCueAsHTML()` builds
  DOM nodes there. Step 4b gives the engine what it needs, the cue times of
  the `hidden` and `showing` tracks, by a call from `text_tracks.rs`
  (`EngineHost`), and reads the active set back; `activeCues` is an empty
  list until then and `list_cues` is the place that reads it.
- *The file limit is 4 MiB, not 16 MiB.* In a release build (`cargo test
  --release -p swb-web --lib webvtt -- --nocapture`) the parse of 4 MiB
  takes 18 ms (typical cues, 46,385 of them) and 21 ms (the smallest cues:
  100,000 kept, the rest dropped); 13 hostile shapes of 4 MiB (huge
  timestamps, lines of `-->`, CR alone, NUL alone, BOMs, a 4 MiB line,
  `NOTE` blocks) take 2 to 26 ms. 16 MiB would take about 75 ms. (The
  `dev` profile, whose workspace crates build at `opt-level = 1`, took 89
  ms for 16 MiB, 57 to 64 ms for 8 MiB and 27 to 34 ms for 4 MiB.) One task
  must stay under 50 ms, and the cues' records, made in the same task, take
  a few ms more. The storyboard has 36 cues in 3 KB; a feature film's
  subtitles are 100 to 200 KB. A larger file is an `error` at the `track`
  element.
- *Named references in cue text.* Chromium decodes every HTML named
  reference; `webvtt.rs` has the six of WebVTT, the Latin-1 set of HTML 4 and
  a few typographic ones (backlog: the full table).
- *`<track>` is not loaded again* when `src` or `kind` changes after the
  load started, and a `track` element that moves to another document keeps
  its record in the first document (backlog). A `track` with a `data:` URL
  gives `error` (Chromium: `load`): the path of `fetch::start_request`
  that `fetch()` uses too fails on `data:` URLs (backlog).

**How the tracks behave** (all measured, `docs/player-diagnosis.md` 9.7):
the list is the `track` children in tree order, then the added tracks;
`sync` makes it match the DOM when a script reads the list, a track's
`track`, `readyState` or `mode`, and when the engine says that a `track`
child changed. A `track` element that moves to another media element
leaves the first list (`removetrack`) before it joins the second
(`addtrack`), also when a script reads the second list first (measured; the
review found that the track was lost in this case). A new track queues `addtrack`; one task later the first track
with `default`, if no track of the element is enabled, becomes `hidden`
(`metadata`) or `showing` and queues `change` and the load. Each change of a
mode queues one `change` (Chromium does not join two changes in one task, as
the specification does). The load runs in a task of its own, so `readyState`
is 0 right after the setter; the fetch has mode `same-origin` without a
`crossorigin` attribute on the media element (a request to another origin
fails, also with `Access-Control-Allow-Origin`), else `cors` with
credentials for `use-credentials`. `load` or `error` is a task at the
`track` element when the fetch ends. `cues` and `activeCues` are `null`
while the mode is `disabled`.

**Costs on the page thread.** The parse of one file is one task: at most
26 ms in a release build (4 MiB). `sync` visits the `track` children (at most 257) once per
change of the DOM's child lists. `getCueAsHTML()` makes at most 64 levels
of elements and 64 KiB of text. A track keeps at most 100,000 cues and a
media element at most 256 tracks (`QuotaExceededError`).

**The hero** (media build, JavaScript on, the replay of
`fixtures/js/videojs-player`, scenario `idle`): the storyboard track has
`readyState` 2, mode `hidden`, `kind` `metadata`, 36 cues, the last
`34.858 --> 35.954`, and no active cue. The records of the player log that
concern text tracks (the `track-ev` and `cue` entries: `seen`, `addtrack`,
the list's `change`, three `load` events of the `track` elements that the
page creates, the two `new VTTCue` calls of hls.js's feature test) are equal
to Chromium's three runs of step 3c, 11 of 11. The page reads the text track
members 1.3 to 1.6 times as often as in Chromium (`cues.length` 309 against
195, `textTracks` 39 against 29), and `videoWidth` and `videoHeight`
nearly twice as often (30 against 16), while its reads of `currentTime`
(1,275 against 1,291) and `paused` are equal. The cause is not found
(backlog); the events of the element and of the track are the same. `cuechange`
and the active cues are step 4b.

**What differs from Chromium** (`vtt_tracks.rs` lists the rows): the
serialization of the processing instruction that a timestamp makes
(`<?timestamp 00:00:01.000>` in swb, with `?>` in Chromium; swb's
serializer follows the HTML specification; backlog).

## Implementation notes (M15 step 4b)

The active cues of the text tracks on the media clock: `activeCues`,
`cuechange` (at the track and at its `track` element), the `enter` and
`exit` events of the cues, `pauseOnExit`, the cue boundaries as media due
times, and the storyboard thumbnails of the hero (section 9, "Cue times on
the media clock"). Compared with Chromium 148 on the four cases of
`vtt-tracks.json` that 4a skipped and on `tools/probes/vtt-cues.json`
(five cases, three runs each; the rows are in
`crates/engine/tests/data/vtt-cues.json`).

**Where the code is.** `crates/web/src/cue_timeline.rs` (the cues of one track:
their order, their active flags, the next boundary, the update; no DOM, with its
unit tests in `cue_timeline/tests.rs`), `crates/web/src/text_tracks.rs` ("Cues
on the media clock": the glue that reads the clock, fires the events and tells
the engine), `crates/engine/src/media/cues.rs` (the engine's side: the
boundary as a due time, the tasks), `MediaTask::Cues(CueCause)`,
`CueClock`, `EngineHost::media_cue_clock`, `media_set_cues` and
`media_queue_cue_events` (`crates/web/src/host.rs`), and the tests in
`crates/engine/tests/vtt_tracks.rs` (the Chromium rows) and
`vtt_cues.rs` (the hostile shapes; media build).

**Decision: where the cue times live.** Section 9 said the engine, and 4a
said that step 4b gives the engine the cue times and reads the active set
back. The records stay in the bindings, as in 4a, and the engine gets one
number for each media element: the *boundary*, the media time that the
position must pass for the active cues to change (and a flag that a track is
enabled). The reasons: (1) the algorithm fires events at cue and track
objects, reads and writes `startTime`, `endTime` and `pauseOnExit`, and its
state (the active flags) must change at once when a script edits a cue
(`activeCues` shows it before the events come, measured); with the cue times in
the engine every edit and every read would be a call through `EngineHost`
and a copy of the active set. (2) The engine needs only when to wake and
which kind of change happened (a boundary, a seek, a load). (3) The
bindings already hold the `Rc` records of 4a, and `cue_timeline.rs` is a
pure structure that unit tests can run with 100,000 cues. The engine side is
200 lines (`cues.rs`) and one entry for each media element that has an
enabled track. Section 9's "reads the active set back" is the reads of the
track's `activeCues`, which the bindings answer from their own flags.

**How the clock drives it.**

- *Boundary* (`Media::cue_due`, `step_cues`): while the media clock moves
  (playing, not seeking, not in an underrun, not suspended), the element's
  due time is the page time at which the position passes the boundary (the
  clock runs at rate 1, so it is `now + boundary - position`; with the audio
  clock the pipeline's own conversion is the same difference). At that time
  one unit of the step queues `MediaTask::Cues(CueCause::Boundary)` and the
  bindings run HTML "time marches on": they move the flags of the element's
  enabled tracks from the last position to the position now, queue the
  events sorted as the specification says, fire them in that task and answer
  with the next boundary (`media_set_cues`), which lets the engine queue the
  next task. A start is a boundary at `start`, the end of an active cue at
  `end`; the update comes when the position is *past* the boundary (one
  microsecond later), because a cue is active at its end: an update at the
  exact time of a cue of zero length would see it active, and Chromium
  fires `enter` and `exit` together for it (measured), as HTML does for a
  cue that began and ended between two updates (a "missed" cue).
- *Seek, play, load*: the engine queues `CueCause::Jump` when a seek ends
  (before `timeupdate` and `seeked`, HTML "seek" step 12), `CueCause::Play`
  when playback starts, and `CueCause::Load` when the element loads again.
  No cue is "missed" in a jump; a load forgets the flags. The start of
  playback is not a jump (review fix): a cue that starts at the position of
  the flags and ends before it (a cue of zero length, or one whose end is
  before its start) is missed at the next update of playback, once (HTML
  step 6 counts the cues that start at the last position; `TrackCues`
  keeps whether a step of playback counted them already). An update that
  does not move the position (each edit of a cue and each mode change runs
  one) changes nothing: before the review fix, such a cue at the position
  fired `enter` and `exit` again at every edit, and a script loop of edits
  over 100,000 such cues queued gigabytes of events. Chromium was not
  measured for these shapes.
- *Wake rate*: in virtual time the page wakes at every boundary (the results
  do not depend on the speed of the machine). In real time (`coarse`) the
  engine does not wake for the cues of an element more often than every
  16 ms (`CUE_MIN_GAP_US`, the 60 Hz of the GUI): 100,000 cues of 1 ms make
  a wake every 16 ms with about 16 cues that began and ended since the last
  update, which the update handles as missed cues, not 1,000 wake-ups a
  second. Chromium resolves cues of 1 ms in all three runs of the probe
  (`enter`, `cuechange [M1]`, `exit`) most of the time, but not always (a cue
  of 1 ms was a missed cue in one run), so the rows of 1 ms cues are not
  compared; the 10 ms and 1 ms cues of `cue-short-and-pause-on-exit` are
  (virtual time wakes at each boundary).
- *The first update*: a track that loads or is enabled while its media
  element is paused at its start has no active cue in Chromium (measured:
  `cue-at-position-zero`: a cue from 0 s is not active, with no event, until the
  element's first seek or start of playback, also in the hero's `idle` scenario);
  a seek to the same position (0 to 0) makes it active, and so does the
  start of playback. `CueClock::started` is that state (the engine sets it
  at the end of a seek and at the start of the clock, and a load clears it);
  an enabled track that is not "primed" has no flags, and its first update
  makes them with no missed cues. A media element without a resource has no
  active cues (measured).

**What Chromium does, as measured and implemented** (`vtt-cues.json`):

- A cue is active from its start to its end, both inclusive. `cues` and
  `activeCues` are in cue order: start ascending, end descending, then
  creation order (the file order of a loaded file). A change of `startTime`
  or `endTime` moves the cue in `cues`.
- One update fires the `enter` and `exit` events of all its cues sorted by
  time (`enter` at the start, `exit` at the later of the end and the start),
  then by track order and cue order, across tracks; then one `cuechange` at
  each track that had an event, in the order of the list, at the `TextTrack`
  (its listeners, then `oncuechange`) and at its `track` element. A seek
  that gives the same set fires nothing. The brief of this step said "`exit`
  events before `enter` events"; the measured order is by time (a backward
  seek from D to B and C: `enter B`, `enter C`, `exit D`).
- A change of a cue works as "leave, then join": `addCue`, `startTime`,
  `endTime`, a load and a change of the mode to `hidden` or `showing` set
  the active flags at once (`activeCues` is right after the call) and fire
  `enter` and `cuechange` in a task if the cue is active at the position
  (also for a cue that stayed active: a `startTime` change fires `enter`
  again); `removeCue`, a change that makes the cue inactive, and a change of
  the mode to `disabled` clear the flags silently, with no `exit` and no
  `cuechange`. A track that is `disabled` has no events and `null` lists.
- `pauseOnExit`: the element pauses when the cue exits, also when a seek
  makes it exit (the specification says it does not; Chromium does). The
  `pause` event comes before `exit` and `cuechange`. swb queues the events
  in the engine's own queue behind `pause` (`media_queue_cue_events`,
  `CueCause::Fire`) in that case.

**The cost** (`crates/web/src/cue_timeline.rs`; n cues of a track, T enabled
tracks of the element, k the cues that an operation touches; release
build, `cargo test --release -p swb-web --lib cue_timeline::tests::costs --
--ignored --nocapture`, a track of 100,000 cues):

| Operation | Cost |
|---|---|
| Load of 100,000 cues (order, sets, hash table), after the parse | 10 ms (8.5 ms when all have one start); the parse of 4 MiB is 18 to 21 ms (4a), so the task of a load is about 35 ms |
| Enable a track (flags from a scan of the cues) | 0.2 ms |
| One update during playback (the structure; the engine's call and the dispatch come on top) | 0.22 µs: O(log n + k log k) |
| A seek | O(T (log n + k log k)); over 80,000 cues 4.7 ms, back over 85,000 cues 3.7 ms; a few cues: microseconds |
| `addCue`, `startTime`, `endTime`, `removeCue` of one cue | 0.6 µs for an insert, a retime and a remove together: O(log n + 256) |
| `cues[i]`, `activeCues[i]` | 0.08 µs: O(n / 256) |
| An update that enters 100,000 cues (one start) | 18 ms, and 5 ms to sort its events; the exit of all 100,000: 10.5 ms |

The update of a boundary visits no cue that has no start or end between the
two positions: the cues that a range enters or leaves come from two range
queries on the sorted sets of starts and ends (a `BTreeSet`), the flags are
changed by a merge when more than 32 cues change, and the events are sorted
(k log k). An event costs a dispatch only if the cue has a wrapper (a script
made it, or read it): the 100,000 cues of a loaded file have none until the
script reads them. The hostile cases (`vtt_cues.rs`, unit tests in
`cue_timeline/tests.rs`): 100,000 cues with one start (one update with
100,000 `enter` events, one `cuechange`), 100,000 cues of 1 ms (a boundary
every millisecond: no cue is visited twice), a `startTime` change in a
`cuechange` handler (each change is one more task, and the script bounds
it), `addCue` and `removeCue` in a loop while playing, and cues past the end
of the media (no wake-up). The work that page input causes in one task is
bounded by the cue limits of 4a (100,000 cues a track, 256 tracks); the sum
over the tracks of an element is not bounded (backlog).

**The hero** (media build, replay of `fixtures/js/videojs-player`, virtual
time). *The log of `play-end`*: the storyboard track fires 36 `cuechange`
events, one for each cue, the first at the click on play (the cue from 0
starts to be active then, in Chromium too) and one every 996 ms of media
time; the active cue of each is Chromium's (the `track-ev` entries of `idle` (6)
and `play-end` (42) are equal to Chromium's first runs of step 3c, and the 73
reads of `activeCues` of `play-end` and the one of `idle` are equal in
number). Chromium's events came 1000 ms apart, 49 to 71 ms after the
boundary; swb's come at the boundary, so the times of the log differ. There is
no `cuechange` and no active cue in `idle`. The log showed that the cue times
were not Chromium's doubles (`6.9719999999999995` for `00:06.972`); the
parser now makes a time from whole milliseconds with one division
(`webvtt.rs`), as Chromium does. *Hover*: the popup `div.media-slider-thumbnail`
with `img.media-slider-thumbnail-image` shows the tile of the cue under the
pointer and the label; the rows equal Chromium's run of the same skin
(without the picture-in-picture and fullscreen buttons, which swb does not have
until step 5: the slider is 936.6 px wide instead of 866 px, and the pointer at
50 % and 95 % gives 0:16 and 0:31 with (-193, -326) and (-193, -651) in both
browsers, where Chromium with its buttons gives 0:17 and 0:34); only the
x of the hidden popup differs by 1 px (110 and 111, which Chromium has in two
states of the same run). The page reads the text track members 1.2 to 1.5
times as often as Chromium (`cues.length` 309 against 195 in `idle`); the cause
is still not found (backlog of 4a).

**What differs from Chromium** (`vtt_tracks.rs` and `vtt_cues.rs` run the
rows): cues of 1 ms (Chromium resolves most of them, with a jitter of its own
timer; swb in virtual time resolves each, in real time it treats the ones
within 16 ms as missed cues); the time of an event (Chromium up to 71 ms
after the boundary, swb at it in virtual time); `pauseOnExit` also pauses at
a seek (as Chromium; the specification says no); a media element that
loads again forgets the active flags (what Chromium does after a load was
not measured). Not measured and implemented from the specification: the
order of the `cuechange` events of tracks whose events share one update
beyond the two tracks of `cue-seek-order`, a cue that moves to another
track while active, `VTTCue` `line`, `position` and friends (not part of this
step), and the rendering of cues.

## Implementation notes (M15 step 5)

The Fullscreen API, its style and top layer, the window in the GUI, and the
fullscreen button of the native controls (section 10). Probes:
`tools/probes/fullscreen-api.json` (16 cases, step 1b), `fullscreen-focus.json`
(4 cases), `fullscreen-controls.json` (4 cases, with pixels) and, since the review
round, `fullscreen-frames.json` (9 cases: the activation across frames, the navigation
and removal of a fullscreen frame, a dialog and two levels, the `webkit` removal events),
each three equal runs of Chromium 148 in `crates/engine/tests/data/`; the hero's scenario
`tools/player/steps/fullscreen.json` (three plain runs and three without
picture-in-picture, equal). The tests are listed in `docs/testing.md`
("Fullscreen (M15 step 5)").

**Where the state is.** `swb_dom::Document` (`top_layer/fullscreen.rs`): the stack
of fullscreen elements (the flag `FULLSCREEN` of `ElementData`, bit 64; the
elements are also in the top layer, `TOP_LAYER`), and the queue of the
`fullscreenchange` and `fullscreenerror` events (at most 256 elements and 1024
events; the oldest event goes first). The removing steps of the DOM take a
removed element out of the stack at once (measured: `fullscreenElement` is null
right after `remove()`) and queue one `fullscreenchange`; the event target is
decided when it fires (the element if it is connected, else the document:
measured for removal, a move and `body.innerHTML`). A popover or a modal dialog
that is also fullscreen stays in the top layer when it leaves fullscreen
(`remove_popover`, `close_dialog`). The page's state is `DocumentState::fullscreen`
(`document/fullscreen.rs`): the queued calls with the checks made at the call.

**The calls.** `requestFullscreen()` checks in the order that Chromium shows: a
disconnected element rejects (no activation used), then the permissions (the
document may use fullscreen: the top level, or a frame by `allowfullscreen`,
`allow` and the origin, `Page::fullscreen_allowed_for`), then the transient
activation, which the request consumes (`isActive` false, `hasBeenActive` true).
The consumption takes the transient activation of every window of the page's frame
tree at once, in the calling task (HTML "consume user activation"; review fix:
one click gave one request in an iframe and one in its parent, because the other
documents lost it only at the next update). The frame records and the documents
share one `ActivationLog` (`frames/mod.rs`): each activation has a number, a
consumption marks all numbers up to the latest as spent, and a window has the
transient activation if its number is not spent and its time is less than 5 s old.
`window.open`, the sandbox's navigation rule and `navigator.userActivation` read the
same log. Measured (`tools/probes/fullscreen-frames.json`, `one-activation-*`): a
request in a same-origin frame and one in its parent in one task, in either order:
the first resolves, the second rejects with a `TypeError`, `isActive` is false in
both windows right after the calls, and the second fires `fullscreenerror` at its
own document before the first's `fullscreenchange` and sees the old state
(`fullscreenElement` null there). So the calls that failed their checks settle at
the start of the update (`Page::settle_failed_calls`: promise, then error event,
document by document in tree order), before the update applies the others.
The options are converted by the IDL (`navigationUI`: a bad value rejects with the
`TypeError` of the conversion). `webkitRequestFullscreen()` and its other spelling
return `undefined` and fire the `webkit` events only; the standard calls fire the
standard events only. The rejections are `TypeError`s with Chromium's messages
(`Element is not connected`, `Permissions check failed`,
`Failed to execute 'exitFullscreen' on 'Document': Document not active`).
The transient activation is counted in page time since this step (the 5 s of the
window expired in real time before, so virtual-time tests could not see the
expiry that the probe measures): `Frames::note_activation`, `DocumentState::
activation_state(now)` and `EngineHost::user_activation(now)` take the page time.

**The rendering update.** HTML "update the rendering" runs the fullscreen steps
after the animation events and before the animation frame callbacks
(`Page::run_fullscreen_steps`, `page/fullscreen.rs`): the queued calls of the
documents in tree order, each applied to its document's stack, then, per
document, one task that settles the promises (so a `then` callback runs
first: measured, the promise resolves before `fullscreenchange`) and one task
per event. A document in a frame puts the `iframe` of each ancestor on its parent's
stack (measured: the parent's `fullscreenElement` is the `iframe` and `:fullscreen`
matches it, also the frame's element); an exit pops one level and a frame with an
empty stack leaves its parent's stack; an exit of the parent past its `iframe`
empties the frame's stack. A navigation that replaces the document of a fullscreen
frame (`src`, `srcdoc`, `location`) leaves fullscreen first (Fullscreen's unloading
cleanup, `Page::frame_leaves_fullscreen`, called by `commit_frame_document`): the
old document's stack is emptied and the frame's `iframe` leaves its parent's stack,
and so on up while a stack runs empty. Measured (`frame-navigates-*`): the parent
fires one `fullscreenchange` at the `iframe` with `fullscreenElement` null, `:fullscreen`
no longer matches the `iframe`, the new document gets no event, and
`exitFullscreen()` then rejects; the removal of the frame fires one `fullscreenchange`
at the parent's document (the removing steps already did that). Before this fix the
parent stayed fullscreen over the new document and the GUI kept the toolbar hidden.
`webkitRequestFullscreen()` marks its element (`Document::set_fullscreen_webkit`):
the event of its removal has the `webkit` name too (measured, `webkit-element-removed`:
only the `webkit` names fire, at entry and at removal). A request for the element that
is fullscreen resolves with no event. A frame's own events (the element in the frame, the `iframe` in the
parent) come inner first; only the parent's were measured. The steps run without
scripts too (the native button needs them). The frame becomes due through
`frame_time` and `frame_work_due` (one test of the queues each: the cost on pages
without fullscreen is one field read per document, and a walk of the frame tree
only when the page has frames).

**Style.** The UA rules of the specification in `ua.css` (`:fullscreen:not(:root)`
with `!important`: fixed, inset 0, margin 0, border-box, no min and max sizes,
width and height 100 %, no transform; `object-fit: contain` without it;
`iframe:fullscreen` loses border and padding; `:fullscreen::backdrop` black). The
root's `overflow: hidden` while an element is fullscreen is a fix-up in
`cascade.rs` (like `modal_inert`: one `:root:has(:fullscreen)` rule would scan the
root's subtree at each restyle of the root). `:fullscreen` and
`:-webkit-full-screen` are one state bit (`ElementState::FULLSCREEN`), set from
the flag byte; a change restyles the element, the root, and the rules that depend on
the state (`Change::TopLayer`, `dom_changes.rs`), not the document.
`(display-mode: fullscreen)` follows the top-level document's stack
(`MediaEnvironment::fullscreen`); a change computes the styles again only if an
`@media` condition of the document tests `display-mode`
(`Stylist::uses_display_mode`; a scoped stylist of a shadow tree is not
asked: backlog).

**The rest of the document is blocked** as by a modal dialog (measured in
`fullscreen-focus.json`: `focus()` of an element outside does nothing, Tab stays in
the element, a click outside cannot reach it, and the element that had the focus
outside loses it, with `blur`, before `fullscreenchange`):
`TopLayerState::blocking` is the last element of the top layer that is a modal
dialog or fullscreen, the same `modal_inert` and tab order as ADR 0037 section 7.
Measured in the review round (`fullscreen-frames.json`, `dialog-in-fullscreen` and
`two-levels`): a modal `dialog` inside the fullscreen element takes the clicks and
the focus (a click or `focus()` outside it reaches the dialog or nothing, Tab cycles
in it, a key Escape sent to the page cancels and closes the dialog, and the next one
is an ordinary key of the page: the headless run keeps the element fullscreen, and
swb's engine, which gets the key from the test and not from the GUI, does the same);
with two levels (an element, then a descendant) the inner one blocks the
rest, a click reaches only it, `exitFullscreen()` pops one level (`fullscreenchange` at
the inner element). swb equals Chromium in both except the focus fixup after the dialog
closes: Chromium blurs the focused button of the closed dialog (`blur`, `activeElement`
the body); swb's fixup only clears the focus of a node that left the document, so the
button stays focused in the closed dialog (a departure in the test; the same for a dialog
outside fullscreen; backlog "focus fixup of an element that stops being rendered").

**Headless.** The viewport, `screen` and `innerWidth` do not change; swb's
`outerWidth` and `outerHeight` stay the viewport's (headless Chromium makes them
800 x 600 in fullscreen: a departure); Escape and F11 are keys of the page.

**The GUI** (`gui/mod.rs`, `Page::is_fullscreen`, `Page::exit_fullscreen_fully`): at
each wake-up `sync_fullscreen` follows the top-level document's stack: the toolbar
goes (`toolbar_height()` is 0; `Composer::with_toolbar` has no toolbar rows), the
window becomes borderless fullscreen, the viewport is the window's size and the page
gets `resize`. Escape while a document is fullscreen calls `exit_fullscreen_fully`
(every stack is emptied, one `fullscreenchange` for each element), and neither its
press, nor its repeats, nor its release goes to the page (the flag
`swallow_escape_release` also clears when the window loses the focus, so that a release
that never came does not eat a later one). The requests that wait at that moment fail:
their promises reject with a `TypeError` ("Permissions check failed") with a
`fullscreenerror` at the next update, and their entries are freed (they used to stay
pending, as GC roots, up to 256 for each Escape). No Chromium measurement is possible for
this race (a real request settles at the next update; the key is another task). Ctrl+L
does nothing while the window shows a fullscreen document (the keys go to the page; there
is no address field to focus). A notice "Press Esc to exit full screen" shows for 4 s
after each entry, centered near the top, a dark pill drawn by the composer over the page
(`Composer::set_notice`, `Toolbar::notice_list`; the page cannot cover or move it); the
event loop wakes at its end (`notice_until` joins the wake deadline: no timer and no busy
loop). A window that the desktop takes out of
fullscreen takes the page out: only after the window was seen fullscreen once (a
window manager answers late, and Xvfb never). Checked on Xvfb `:77` with real X
events (XTEST): the click on a button shows the page over the whole window, Escape
restores the toolbar. Not checked: the borderless window itself and the exit
through the desktop (Xvfb has no window manager).

**The native controls.** A click on the fullscreen button of `<video controls>` (once
the metadata is known; it is dimmed before) requests fullscreen for the video with
the activation of the click, or exits if the video is fullscreen
(`Media::controls_click_button` notes it, `DocumentState::controls_up` queues the
call); no `click` event reaches the page. In fullscreen the controls fill the
viewport and the button draws the icon that leaves it (the shape comes from the pixel
measurement of Chromium's control, four L polygons in the 20 px icon box: its pixels
agree with Chromium's within the grid of the probe). Departure: Chromium keeps the round background of the clicked
fullscreen button also when the pointer is elsewhere (the pixels around the icon are
a little grayer); swb draws none (backlog).

**What differs from Chromium** (`fullscreen_api.rs`): `pictureInPictureEnabled` and
the other picture-in-picture names, `screen.orientation.lock`, `outerWidth` and
`outerHeight` in fullscreen, `visualViewport` (swb has none), the background circle
above. Not measured and implemented from the specification: the `fullscreenerror`
events of a frame's own document, `navigationUI` (accepted, no effect), a request
that arrives while another is pending for the same element (both resolve), the
order of events of two documents in the same update, and the permissions policy of
a cross-origin frame with explicit origins in `allow` (counts as allowed).

**Costs.** The checks of a call cost one flag read and one comparison of the
page time. A removal of an element costs the walk of its subtree that the removing
steps already make. The steps cost nothing without queued work; each update with
work walks the frame tree once. The page thread's work that page input causes is
bounded: 256 queued calls per document, a stack of 256, 1024 queued events; a
request loop with an activation each (a click each) is one request per click.

## Implementation notes (M15 step 6a)

The hero's keys, the auto-hide of its controls, the seek and pause by the time slider and the
video, and its menus, compared with Chromium group by group ("Keys, auto-hide, seek and menus"
in `docs/testing.md`; the diagnosis is `docs/player-diagnosis.md` 3.3, 3.6, 3.7 and 3.10). Of
the four scenarios the keys and the auto-hide were equal to Chromium's states already (28 and
12 groups); three differences of swb were found and fixed, each with a test against Chromium's
answer:

**`focus()` in an animation frame after content became rendered.** The Settings menu opens a
popover with `showPopover()`; the animation frame after it, Video.js highlights the first item and
calls `focus({preventScroll: true})`. In Chromium the item has the focus (`document.activeElement`
is the item, and the keys then move through the menu); in swb the focus stayed on the button. The
check "is it rendered" (`DocumentState::script_is_rendered`) after a DOM change computes the style
of the element and its ancestors only; when an element of that chain has a `transition`, the read is
a style change event, and the query runs the style pass of the whole document (ADR 0044 section 3):
`self.styles` is the full map afterwards, the chain is not kept, and the check looked for the
ancestors in the empty chain map and found none. It uses the full map now
(`rendered_in_full_styles`). Probe `tools/probes/player-focus.json` (5 cases: a popover with a
transition, a focus a frame later and at once, a class that shows a box with and without a
transition, a box that stays hidden), test `crates/engine/tests/player_input.rs`.

**Pointer capture.** The time slider calls `setPointerCapture(e.pointerId)` in its `pointerdown`
handler and sets its state (`data-pointing`, `data-interactive`, `data-dragging`), seeks and
focuses its thumb from the events that follow; swb had no `setPointerCapture`, the call threw, and
the rest of the handler did not run (`pointerup` and `click` went to the slider's children,
`document.activeElement` stayed the play button). The three methods are in `pointer-events.idl`
(`partial interface Element`); the document keeps the pending target (`document/pointer_capture.rs`:
`setPointerCapture()` counts while a button is held, an id other than the mouse's 1 throws
`NotFoundError`, a detached element `InvalidStateError`; `hasPointerCapture()` is true as soon as
the call returns), and the page makes it effective (`Page::process_pending_capture`, events.rs) at
the start of each pointer event and at the end of a press. Measured in Chromium 148
(`tools/probes/pointer-capture.json`, 5 cases, three equal runs): the pointer events, with the
compatibility mouse events, go to the capture target while the pointer is captured, wherever it is,
and there are no boundary events while it moves; on the capture the old target gets `pointerout` and
`pointerleave`, the new one `pointerover` (an ancestor of the old target: no `enter`), then
`gotpointercapture` (bubbles, composed, not cancelable), then the same `mouse` events; `pointerup`
and `mouseup` go to the target, then `lostpointercapture`, then `click` at the common ancestor of
the pressed and the capture target (the slider); after the click the boundary events from the
target to the element under the pointer follow (no `pointermove`); a target that leaves the
document loses the capture at the document at the next pointer event. Cost: a field read at each
pointer event; the three methods are O(1); a handler that asks for a capture from a capture event is
handled at the next pointer event, one per event (`pointer_capture_hostile.rs`). Not implemented:
`pointercancel`, touch and pen, `onpointerrawupdate`. Not measured against Chromium: a capture in a
frame document's own press (it works in swb, as in the page's own document).

Review fixes (the same step). Every path that releases the last button ends the capture
(`Page::implicit_release`, events.rs: the buttons are counted as up before `pointerup`, then the
pending target is cleared and `lostpointercapture` fires after `mouseup`): the release on the capture
target, on nothing, on a default control of a media element, and over a frame. Measured in Chromium
148 (two more cases of `tools/probes/pointer-capture.json`, three equal runs): a
`setPointerCapture()` in a `pointerup` listener has no effect (`hasPointerCapture()` is false in the
listener, in `mouseup` and `click`, in a microtask and after the next move, and there is no
`gotpointercapture`); a capture that the top document made at `pointerdown` keeps the moves, the
`pointerup`, `mouseup`, `lostpointercapture` and `click` at the capture target while the pointer is
over a same-origin `iframe` (the frame's document gets no event during the press), and the frame gets
the boundary events and moves after the release as without a capture.

**`resize` before `seeked`.** A seek to a place where the buffer holds another rendition shows
the frame of the new size at the end of the seek; Chromium fires `resize` before `seeked`
(`seeking`, `waiting`, `resize`, `seeked`; the hero's key `0` from 720p to 540p, and a click on the
slider while paused), swb after `canplaythrough`. The pipeline reports `Resize` before `SeekDone` now
(`swb_media::pipeline::Pipeline::finish_seek`); test `crates/media/tests/feed_switch.rs`.

**What differs from Chromium.** The playheads: Chromium's seek takes 24 to 400 ms of decode time
before `seeked` and swb's virtual clock does not count it, so the playhead of swb is ahead by that
much per seek (the tests compare jumps and places). The hide of the controls after the load comes at
2.0 s (Chromium 2.3 s: its scripts run 0.3 s into the load; in real time the two start the same).
`data-highlighted="pointer"` on the item under a still pointer in an opening submenu: in Chromium's
run the page gets a `pointerenter` for the item that comes under the pointer ~80 ms after the menu
changed and again ~70 ms later; swb sends the boundary events at DOM changes (M12 feature 3a), not
when a transition ends. Standalone probes did not reproduce Chromium's events after a transition
(the probe tool runs with animations off; backlog). After `>` swb plays at rate 1 while
`playbackRate` reads 1.25 (owner decision: other rates are not in M15); `ratechange` is equal. The
key `i` is compared with Chromium's run without picture-in-picture (a plain run also has
`enterpictureinpicture` and `leavepictureinpicture` on the video and the button's `data-pip`).

**GUI.** Checked on Xvfb `:77` with the release media binary and real X events: the click on play,
`k`, `m`, ArrowRight, `f` and Escape, the controls that hide 2 s after the last move and come back on
a move behave as in the automation (the keys need the keyboard focus that a window manager gives
the window: the script gives it with `XSetInputFocus`; Xvfb has none, so without it no key reaches
the page).

## Implementation notes (M15 step 6b)

swb's slow replay, and with it the hero's buffering spinner and its rendition switches, compared
with Chromium group by group ("The slow replay, the spinner and the quality menu (M15 step 6b)" in
`docs/testing.md`; the diagnosis is `docs/player-diagnosis.md` 2, 3.8 and 3.9).

**The slow replay (`--replay-slow RULE`, repeatable, needs `--replay`).** The rule text is the replay
tool's `--slow`: `after=N,count=N,delay=MS,rate=BYTES,stall,match=REGEX`. Of the requests whose URL
matches the pattern the first `after` are served at once, the next `count` (all the rest without it)
are late by `delay` ms plus body size / `rate` seconds, or never with `stall`; the first rule that
matches a request counts it and decides. `swb_net::slow` parses the text as `routing.parse_slow_rule`
does (the same examples are read by both: `crates/net/tests/data/slow-rules.json`, read by
`slow.rs` and by `tools/tests/test_slow_replay.py`). The edge cases are the same in both: a number
is ASCII digits and at most a `u64` (anything else is an error), a `delay` above one hour is one
hour (and so is `delay` plus the time of `rate`), `count=0` makes no request late, a key that repeats
keeps its last value, `match=` is the first one in the text, and `stall=1` is an error. One
difference stays: the replay tool counts only the requests that are in the fixture (not the hops
of a redirect: it intercepts the answers it serves), swb counts every request that the page starts,
at its start, so a request that is not in the fixture counts in swb. The pattern is a JavaScript regular expression
(`swb-js-regexp`, no new dependency; the Python tool uses `re`: the patterns of both are plain
here), searched in the URL without its fragment. Bounds: 32 rules, 1,024 bytes of pattern, the
first 8,192 characters of a URL, 1,048,576 steps and 1 MiB of backtracking memory per match (a match
that runs out counts as no match), a delay of at most one hour. Only `http:` and `https:` requests
count, as the replay tool sees them. Only the command line gives rules.

*Where the delay is.* The design of the diagnosis (a wrapper `Fetcher` that sleeps) was not used: a
sleep blocks a loader thread, a delay of 6 s must count as 6 s of the page's clock in virtual time,
and the page thread must not sleep. The delay is on the page's side, in page time:

- `SlowFetcher` wraps the fetcher and carries the rules (`Fetcher::slow_rules`, default `None`;
  the `Arc` and `Box` impls, `InitScriptFetcher`, `RecordingFetcher` and `ExtendingFetcher` pass it
  on). It changes no answer.
- `Loader::enqueue` asks the rules once per request, on the caller's thread, so that `after` and
  `count` follow the order of the requests and not the order in which the threads end. The worker
  fetches at once and marks the `Completion` (`late`: `After(duration)` once the size of the body is
  known, or `Never`). The loader counts the requests whose completion the page has not read
  (`unread_requests`; until 2026-12-30 it counted until the worker had sent the completion, and a
  worker that lost the CPU after the send left the page waiting for ever).
- The page holds a late completion (`page/late.rs`) until its clock has passed the delay, counted
  from the completion's arrival, and then handles it as if it had just come (the held completions
  of `completions.rs` follow). Its due time is part of `next_task_time`, so the loops of the GUI and
  of the headless runs wake for it as for a timer, and `is_idle` is false while one waits.
- In virtual time the clock jumps to the due time when nothing else can happen: `late_wait` reads
  `unread_requests` first (0: no completion is still to come), then drains
  the channel (after a wake-up the loop runs again), and only
  then, with only late completions pending and no media pipeline or frame busy, `run_until` and
  `wait_until_loaded` treat the page as not loading and jump to the next task or due time. A frame
  whose own request (its document, or a subresource of it) is in the late list is not busy (every
  request of the loader has completed at that point, so a loading frame waits for something else
  exactly when none of its requests is in the list): a late `<iframe src>` loads at its delay in page
  time. In real time the loop waits for it. A delay of 6 s is 6 s of `performance.now()` and of the timers, and
  the test takes no real time.
- A `stall` completion is held for ever and is no work for idleness or for the jump; its request
  stays pending, as in Chromium.

The time counts from the arrival of the completion, not from the start of the request: in virtual
time they are the same page time (the clock does not jump while a request is in flight, except to
the frame that held completions wait for), in real time the fetch of a replay takes under a
millisecond.

*A request that the page no longer waits for* leaves the list at once and moves neither the clock
nor the idleness (Chromium: the abort cancels the request, the page is idle at the time of the
abort, not at the delay). `Loader` counts its calls of `cancel`, `cancel_client` and `cancel_all`
(`cancellations`, one atomic counter); the page compares it with its last reading when it looks at
the list (`release_due_late`, `late_wait`, `is_idle`, `hold_late`), and after a change it scans the list
once and drops the completions that `handle_completion` would ignore: not the document's request, a
frame's request or client, a call of `fetch()` or `XMLHttpRequest` that script still waits for, or a
subresource of the document. This covers `xhr.abort()`, an `AbortController`, `Page::stop`, a
navigation (the retirement of the old document cancels its client and clears its tables) and the removal of a frame. A dropped
completion goes through `handle_completion`, which ignores it and frees its budget and its place in the
queue of the document's fetches. A completion that arrives for a request cancelled before it came is not
held (`hold_late`). A call of a frame document's script that script aborts stays held until its time
(the frame's client counts as awaited): that case is in the backlog.

*What it does not do.* The media byte source (`Loader::open_media`, the `Range` requests of
`<video src>`) and CORS preflights are not delayed; the hero's `XMLHttpRequest` segments are. Chromium's
tool delays the `Range` requests of a media element too (a file player; the M14 pipeline reads at its
own pace).

*Cost.* Page thread: one regex search per rule for each request that the page starts (bounded as
above; a plain pattern takes microseconds), one list comparison per pump when nothing is late, an
insert in a sorted list per late completion (at most the requests in flight, each holding its
response body, which the page's budgets count), one atomic read per pump while the list is not empty,
and one scan of the list (a few hash lookups per entry) after each cancel call while it is not empty. Net threads: none (one atomic counter per request).
Without `--replay-slow` the added cost is one `None` check per request.

Tests: `crates/net` (`slow.rs`: the rule text, the window of `after` and `count`, the first rule,
the rate, `stall`, the fragment, non-http URLs, a runaway pattern, a long URL, the shared examples;
`loader.rs`: a late request completes at once with its mark and `unread_requests`),
`crates/engine/tests/slow_replay.rs` (17 tests: 6 s late is 6 s of page time and no real time, the
same page time in every run, the rate, `after` and `count`, a timer between request and answer, a
stall that neither answers nor hangs the loop, a late script that delays `load` in page time, a real
time run, no rule: no change; a late frame document and a late script of a frame delay `load` in page
time; an `xhr.abort()`, an `AbortController`, a navigation and `Page::stop` leave no late completion
that moves the clock; 12 waves of aborted stalled 4 MiB requests do not exhaust the budget), `crates/swb/src/main.rs` (the option).

**The spinner (works item 7).** With `count=2,delay=6000,match=/1\.m4s` swb already equalled
Chromium once the slow replay existed: `waiting` at the playhead 3.88 s (Chromium 3.899 to 3.901)
with `readyState` 2, the spinner's `data-visible` 499 to 500 ms after `waiting` (Chromium 499 to 500),
the data 6.0 s after the request, `playing`, `canplay` and the spinner's end in the same ms. After the
data the appends are the same bytes in the same order on both buffers (the 720p init segment and
segment 1, 360p segments 1 and 2 over the same range, 540p segment 3, 720p segments 4 to 8), and the
`resize` events have Chromium's sizes at the playheads 3.96, 7.97, 11.97 and 15.97 s (Chromium 3.97,
7.93 to 7.95, 11.94 to 11.95, 15.94 to 15.96). The six Chromium runs (three plain, three without
picture-in-picture) agree in the calls and events and within 15 ms in the times. The scenario is
`tools/player/steps/slow.json` (17 groups), the test `a_slow_replay_stalls_the_hero_and_shows_the_spinner`.
Departures, each with its reason in the test:

- the times: Chromium's media clock starts 70 to 90 ms after `playing` (the audio renderer: a
  `timeupdate` at 250 ms reads 0.18 s), so its `waiting` is at +3976 to 3991 ms and swb's at +3879 ms
  (the playheads are equal); Chromium's slow answer comes 48 to 59 ms after its `delay` (the replay
  tool carries 1.9 MB through the DevTools protocol) and its pipeline resumes 17 to 28 ms after the
  append, so `playing` is at +6070 to 6087 ms, swb's at +6000 ms. The test accepts swb's moments from
  130 ms earlier to 20 ms later;
- after the stall Chromium's `playing` reads the playhead 3.968 s and `resize` comes first (`resize`,
  `canplay`, `playing`, `canplaythrough` within 6 ms); swb's reads 3.879 s and `resize` comes 83 ms
  later, when the 720p frame is current. Chromium's clock resumes at the end of the audio that it had
  given to the output (3.968 s), 69 ms past where `waiting` read; swb's headless clock has no output
  latency and resumes where it stopped (the GUI has the real audio queue);
- `endOfStream()`, `sourceended` and the `durationchange` to 35.925 s come 4 s after the data in
  Chromium (at the playhead 8.1 s) and 200 ms after it in swb. hls.js's audio controller asks for the
  end of the stream only when its audio track switch is complete; the switch completes at the first
  tick (every 100 ms) that finds the playing fragment changed, and each switch of the video level
  starts another. The 13 appends and four level switches after the data take 130 ms in Chromium and
  no page time in virtual time (ADR 0048 section 4: an append finishes at the page time of its
  call), so a tick falls inside the burst in Chromium: the last switch (to 720p) starts after it and
  ends at the next change of the playing audio fragment; in swb the tick comes after the burst and
  the switch ends at the first change. hls.js's own debug logs of both runs have the same messages in
  the same order. The `checkFragmentChanged` and `_streamEnded` logs of a scratch copy of the adapter
  (docs/testing.md) show the audio controller's `switchingTrack` still set after the first change of
  the playing fragment in Chromium (it clears at the second change, playhead 8.05 s, and the end of
  the stream follows) and cleared at the first in swb (playhead 3.98 s); a real-time run has the
  burst too;
- the Replay button's tooltip opens 628 to 639 ms after `ended` in five of Chromium's six runs (1,491 ms
  in one) and 1,400 ms in swb: the controls
  fade in by a transition, and swb finds the button under the still pointer at the next hover update
  (DOM changes, scrolls, resizes, completions), not when the transition makes it visible (the backlog
  item of step 6a).

**Rendition switches by the quality menu (works item 8).** The four choices (1080p HD 8.6 Mbps, 360p,
2160p, Auto) equalled Chromium's calls already (step 3c); the group test adds the state after each
choice: the `remove()` ranges on each buffer, the reopening (`sourceopen`) and `duration`, the init
segments and the segments after them, `endOfStream()`, `sourceended`, the size of the frame at the
end of the group (1920 x 1080, 640 x 360, 3840 x 2160), the spinner (never on), no `waiting`, no error.
The scenario `quality` runs with the clicks at Chromium's playheads: the steps of swb take no real time
and Chromium's calls before the click on an item take 2 s per group, so `swb_run.py --extras` has a
form `B/A` (seconds to wait before and after a group). Departures: the audio segment that Chromium
appends after 360p (step 3c: its `remove()` of an ended source finishes 37 ms after the call); the
controls' auto-hide state at the end of a group (Playwright's calls after the last Escape take 1.3 s
against 0.6 s, so the hide at 2.0 s falls in different groups; the scenario `autohide` compares it);
the playhead at the end of a group, 0.08 to 0.09 s ahead in swb (the clock start above). The test
fails without the reopening of the ended source (shown once by disabling `reopen`) and without the
delay (shown once by making the late completions due at once).

*The reopening of an ended source.* The new probe case `reopen-ended` of `tools/probes/mse-lifecycle.json`
(three equal Chromium runs, `crates/engine/tests/data/mse-lifecycle.json`) measures what reopens an
ended source: `appendBuffer`, `remove`, `timestampOffset`, `mode` and `changeType` set `readyState` to
`open` in the call and queue `sourceopen` before `updatestart`; `appendWindowStart` and
`appendWindowEnd` do not reopen; `abort()` and `duration = x` throw `InvalidStateError` on an ended
source; `remove(20, 30)` past the duration throws `TypeError`; after a `remove()` the page sets
`duration` and calls `endOfStream()` again (hls.js's order), with `sourceended` and `durationchange`.
swb equalled every row (`mse_lifecycle_matches_chromium`), so no engine change was needed.

**GUI.** Xvfb `:77`, the release media binary with `--replay-slow` (real time) and no sound (`--remote-port`
and `--no-audio-output`: no audio output), real X events: a click on play, the stall at 3.89 s with
`readyState` 2, the spinner's `data-visible` and its rectangle (a ring at the center of the video, the
screenshot `out/m15-f6b/gui-slow-2-stalled-spinner.png`) 0.5 s later, and the end of the stall with the
data at 6.0 s (`readyState` 4, 1280 x 720); then Settings, Quality and 360p by real clicks at the
playhead 12.2 s: the frame stays 960 x 540 until 15.96 s and is 640 x 360 from there (the choice
flushes only the range ahead of the next segment, as in Chromium).

## Implementation notes (M15 step 7a)

The hero in the GUI against the budgets of works items 9 and 10 (the tool and its method are in
`docs/testing.md` "The hero in the GUI"; runs in `out/m15-f7a/`, local). Release media build, window with a
1280 x 720 viewport, the replay of `fixtures/js/videojs-player`, three runs of each case. The machine was
the owner's desktop (load average 2 to 3: a Chrome at 70 % of a core over its lifetime, Firefox, Spotify), not
idle; the CPU of a run is per process, so only contention could move it.

**Changes.** `swb --init-script` works in the window (it was `--headless` only): the marks of
`tools/player/gui-marks.js` come to the log as console lines, so the runs with sound have them. The window
gives Escape to the page first and stops the load only when the page did not handle it (`gui/mod.rs`
`handle_page_key`): before, the key never reached the page, so no popover (the player's menus) closed by
Escape in the window. `XDisplay.focus` and `XDisplay.key` in the tools. No engine change.

**Budgets, swb against Chromium** (Chromium: `player_budget.py`, three runs, headless shell; swb: the
`hero:session:full` and `hero:quality:full` runs of `--check`, worst of three):

| Budget (works item 10) | Limit | Chromium | swb |
|---|---|---|---|
| CPU playing 720p (all threads) | 200 % | 78.6 (renderer 34.5, GPU 43.9) | 107.4 to 108.1 (main thread 98.4, decode 8 threads about 1 each) |
| RSS above the page before play | 600 MiB | +122 | +210.7 to 226.9 |
| dropped frames, 20 s | 0 | 0 | 0, 0, 0 (of 480) |
| `canplay` from the navigation | 1.5 s | 416 ms | 396 to 456 ms |
| click on play to the first frame | 300 ms | 38 ms (rVFC) | 47 to 89 ms (first `sync` line, see below) |
| seek playing, to `seeked` / to the frame | 500 ms | 258 / 349 ms | 67 to 91 / 122 to 154 ms |
| seek paused, to `seeked` / to the frame | 250 ms | 117 ms / - | 38 to 44 / 80 to 86 ms |
| CPU paused, ended, against the page before play | page + 1 | 2.5, 2.1 against 2.4 | 1.2 to 1.4, 1.1 to 1.4 against 1.9 to 2.1 |

The page before play costs 1.9 to 2.1 % (Chromium 2.4).

**Definitions.** `first_frame_ms` is from the page's `click` on the play button to the first `sync` line after
it. The `sync` line is written when the pipeline presents the frame to the page; the page's draw that puts it
on the screen comes after the line, about one page frame (12 to 25 ms of render) later. The number is
therefore optimistic against Chromium's (`requestVideoFrameCallback`), and a 300 ms limit does not need more.
The memory limit of works item 10 (600 MiB above the idle page) counts the peak (`VmHWM`) as well as the
settled value: the budgets have both (`rss_above_idle_mib`, `rss_peak_above_idle_mib`). The sync measure of
works item 9 is M14 works item 4's: the raw `media - video` of the `sync` lines within one frame period of
the file (41.7 ms at 24 fps). The "excess over a period plus the draw time" below is a diagnostic number
with its own budgets, not the works measure.

**The cost of the marks.** `gui-marks.js` polls the rectangles of the controls every 250 ms
(`querySelectorAll` and `getBoundingClientRect`, which force a layout also while the video plays). The cost
is in every phase, so the `*_above_page` numbers cancel it; the absolute CPU numbers (`playing.cpu_pct`,
`quality.cpu_pct`, the page before play at 2.0 %) include it. It is not measured: step 7c measures it with
an A/B run (the tool computing the rectangles once per click) before the absolute numbers go into a
comparison with Chromium.

**Budgets.** The limit of each hero budget is the worst of the case's three runs in the final `--check` runs
(`out/m15-f7a/hero-check.json`, `hero-audio-check.json`) plus 25 %, rounded up (CPU % and ms to 5, MiB to 10,
dropped frames to 5), never looser than the works limit unless the budget is a known miss; the idle states
are the page plus 1 point, and the ratios keep their works-level limits. `HERO_LIMITS` in `media_gui.py`
holds each limit with its worst value and `HERO_WORKS` holds the works limits and the known misses; the
tests check the rule, that every budget is within its works limit except the listed misses, and that every
listed miss has a budget above its works limit. The limits were set after the check runs; the stored runs
pass them (24 budgets, none failed, the excess recomputed with the definition below). Step 7c reruns all
hero suites with `--check` after it reduces the main thread's load.

| Budget | Worst of 3 | Limit | Works limit |
|---|---|---|---|
| `session` `playing.cpu_pct` | 107.85 | 135 | 200 |
| `session` `playing.rss_above_idle_mib` | 217.6 | 280 | 600 |
| `session` `playing.rss_peak_above_idle_mib` | 242.7 | 310 | 600 |
| `session` `playing.dropped` | 0 | 0 | 0 |
| `session` `playing.fps_ratio` | 1.0 | >= 0.98 | |
| `session` `start.canplay_ms` | 430.4 | 540 | 1500 |
| `session` `start.first_frame_ms` | 88.7 | 115 | 300 |
| `session` `seek_playing.click_to_frame_ms` | 148.0 | 185 | 500 |
| `session` `seek_paused.click_to_seeked_ms` | 42.0 | 55 | 250 |
| `session` `seek_paused.click_to_frame_ms` | 86.1 | 110 | 250 |
| `session` `paused.cpu_above_page_pct`, `ended.cpu_above_page_pct` | -0.6, -0.75 | 1.0 | page + 1 |
| `quality` `quality.cpu_pct` | 125.73 | 160 | 200 |
| `quality` `quality.rss_above_idle_mib` | 270.8 | 340 | 600 |
| `quality` `quality.rss_peak_above_idle_mib` (miss) | 643.2 | 810 | 600 |
| `quality` `quality.waiting_marks` | 0 | 0 | 0 |
| `quality` `quality.dropped` (miss) | 30 | 40 | 0 |
| `sync` `sync_long.max_ms` (miss) | 77.94 | 100 | 41.7 |
| `sync` `sync_seeks.max_ms` (miss) | 82.28 | 105 | 41.7 |
| `sync` `sync_switches.max_ms` (miss) | 118.19 | 150 | 41.7 |
| `sync` `sync_long.excess_max_ms` (diagnostic) | 15.47 | 20 | |
| `sync` `sync_seeks.excess_max_ms` (diagnostic) | 20.46 | 30 | |
| `sync` `sync_switches.excess_max_ms` (diagnostic) | 43.59 | 55 | |
| `sync` `sync_long.audio_share` | 0.999 | >= 0.99 | |

**What misses**, by works item; these budgets stay at swb's level as regression guards until step 7c.

- Item 10, dropped frames while the page animates. The main thread is 98 % busy while the hero plays (the
  frame log: 12 to 25 ms of page render for each of 43 presents a second, the page's own 60 Hz frame
  callbacks and the 24 video frames; 107 % is the whole process), so a menu that opens or the controls that
  fade in take frames: `hero:quality:full` drops 25 to 30 frames in 28 s in the three check runs (the quality
  choices: the clicks on the menu at 3.7 to 7 s, 12.4 to 15.7 s and 21.5 to 24.7 s of the run; one more at
  each switch to 720p). The CPU limit is met by a large margin, the dropped-frame limit of 0 is met while
  the page is still (`session`), not while it moves. This is also item 8's "no glitch" at the quality
  choices (no stall, no audio gap, but dropped frames). The fix is less page work per frame or a second
  thread for the raster (backlog).
- Item 10, memory at 2160p: the peak resident memory goes above +600 MiB over the page (VmHWM 1.09 GiB:
  +599 to +602 in the first runs, +637 to +643 in `--check`, which had a longer choice window); the settled
  value is +260 to 271 MiB. The budget `quality.rss_peak_above_idle_mib` guards the peak.
- Item 9, sync by M14 item 4's measure: the raw `media - video` maximum is 74 to 78 ms over the stream, 80 to
  82 ms after the seeks and 106 to 118 ms after the quality choices, against 41.7 ms (below).

**Sound** (`--audio pw-private`; three runs, `hero:sync:full`; isolation: the tool's proofs passed, and
`ss -xp` on a running swb showed two sockets, the private Xvfb's and `tmp/pw-private/pipewire-0` of the private
daemon, and the three `PIPEWIRE_*` variables of the private client environment; `PULSE_SERVER` and the owner's
`PIPEWIRE_*` names are unset). `media - video` of the `sync` lines (frame period 41.7 ms). The excess is a diagnostic number: for each line,
`media - video` minus the period minus the render, composition and present time of the first `frame` line
after the `sync` line (the page's draw that puts the frame on the screen):

| Window | Lines | Max (ms) | Lines over a period | Max excess over period + draw time (ms) | Audio clock |
|---|---|---|---|---|---|
| the stream, 36 s | about 1,490 | 74 to 78 | 27 % | 5.3 to 15.5 | 99.9 % |
| after each of 6 seeks (3 s) | about 446 | 80 to 82 | 50 % | 17.1 to 20.5 | 100 % |
| after the 3 quality choices (7.4 s each) | about 683 | 106 to 118 | 39 % | 37.2 to 43.6 | 100 % |

(The first review fixes changed the draw time from the `frame` line before the `sync` line to the one after
it; by the old definition the excess was 0.05 to 5.15, -0.4 to -0.1 and 29.7 to 43.4 ms.) A frame is on the
screen about one period after its time (mean 33 ms; the page draws it after the pipeline presents it). By
works item 9's measure, the raw maximum within one period, all three windows miss. The excess is largest at
the quality choices: it comes in the first 0.2 s of the choice and while the menu animates, when the page
thread is full (the frame is drawn late and the audio clock does not wait), so the audio leads the picture
by up to 118 ms there. There is no jump except the six seeks. The sound recording of the null sink (`pw-private record`, 32-bit float
stereo): the runs of digital silence between the first and the last sound are the end of the stream (11.8,
19.4 ms, then 2.6 to 3.0 s until the replay), the six seeks (54 to 97 ms each, the flush) and the end of the
replay: none within 0.5 s of the `resize` of any of the three switches (640 x 360, 3840 x 2160, 1280 x 720),
so no audio gap at a rendition switch. A gap would show as a silent run of 5 ms or more in the recording
between sounds, near the `resize`.

**The stall in the GUI** (`hero:stall:full` with sound and silent, `--replay-slow
'count=2,delay=6000,match=/1\.m4s'`, the click about 1.1 s into the page, so the stall lasts 2.2 s):
`waiting` and `playing` after it are at 3.88 s (the playhead resumes where it stopped), `resize` to
1280 x 720 comes 97 to 125 ms after `playing` (at 3.98 to 4.01 s). The same as swb headless (3.879 s,
+83 ms); Chromium headless: 3.968 s, `resize` 2 ms before `playing`. The audio output's latency does not
change it. Chromium's GUI was not measured. The cause is not found: Chromium continues up to the end of
the buffered audio, swb stops at the end of what the `waiting` rule says. Backlog.

## Implementation notes (M15 step 7b1)

The hostile-page set got the cases of the player's new APIs (`tools/swbtools/hostile_cases/mse.py`,
`text_tracks.py`, `fullscreen.py`; the list with each case's limit and numbers is in `docs/testing.md`,
"The cases of M15 step 7b1"). 15 cases need a media build (`media_only`), 9 run in both builds (14 and 8
before the review fixes, which added `vtt-cue-retime-flood` and `vtt-list-events-flood`). Each page
checks its limit itself and logs `mse-fail` when the limit does not act. Three runs of each case in the
media build and three in the default build were equal.

**What the cases show.** Every limit of section 8 that the cases reach acts as the table says: the append
error for a `moof` of 16 MiB + 1 and of 4 GiB (no wait for the bytes), for a `trun` that counts more frames
than its box holds, for 100,001 frames in a `moof`, for a frame of 16 MiB + 1, an `avcC` of 64 KiB + 1 and the
65th configuration of a track buffer, for time stamps past 2^53 µs (offsets of ±1e300 and ±9007199255 s, a
`tfdt` of 2^60 ticks), for an insert that adds a range past 4,096 and for an append that passes the work
limit (the worst overlap: 5.6 to 6.0 s of work on the development machine, within the stated 10 s);
`QuotaExceededError` for the 33rd buffer of a source, the 4,097th of a document, the quota of a video buffer
(37 appends of 4 MiB) and of an audio buffer (11 MiB of held bytes after a `moof` that never ends), the
1,000,001st frame of a track buffer and the 16,385th object URL; `remove()` is not refused past 4,096 ranges
(5,000). A `moof` that claims 16 MiB and the broken test segment `v-1-badsize` hold their bytes and fail
nothing until the quota; an `mdat` or a `free` box that claims 4 GiB holds nothing (16 appends of 8 MiB).
Memory: the peak of the media cases is at most 460 MiB (the quota loop: 150 MiB of frames and the page's own
copies); the set's limit is 1,024 MiB. No panic, no hang in 350 lifecycle rounds with calls during an append,
80 appends while the element leaves the document in its own listeners, and 66,000 sources attached in turn.

**Departures from the text above, none of them a defect that changes the behavior.**

- *Box nesting* (section 8, formerly "at most 16 levels inside `moov` and `moof`"). The parser reads the known
  containers on fixed paths and skips every other box whole, without recursion, so a `moov` with a box nested
  100,000 levels is accepted (0.25 s) and the nesting cannot overflow the stack. No code counts levels. The
  review of step 7b1 corrected the table row of section 8 to say this ("fixed depth"), so that the table and
  the code agree.
- *The WebVTT file limit* is 4 MiB (step 4a), not the 16 MiB of section 9: the case uses 4 MiB + 1 (`error`,
  `TooLarge`) and 4 MiB (loads, 100,000 cues kept).
- *`video.error` after an append error* is code 3 (`MEDIA_ERR_DECODE`), also for the append errors of the
  limits; only an init segment that fails with no metadata gives 4 (the append error algorithm of section 2).

**The defect found and fixed.** A script that flips the `mode` of a text track in a loop queued one `change`
event of the track list for each flip (step 4a: Chromium does not join two changes in one task), without a
bound: 8 million flips in 3 s took 760 MiB, and the script's time limit allows about twice as many. A list now
keeps at most 65,536 `change` events that wait for their task (`MAX_QUEUED_CHANGES` in
`crates/web/src/text_tracks.rs`, the bound of the media element's events in ADR 0047 section 10); the
others are dropped with one `warn!` for each media element. The listener still runs for the events that wait
and reads the state. The test `a_flood_of_mode_changes_queues_a_bounded_number_of_change_events` in
`crates/engine/tests/vtt_tracks.rs` flips 300,000 times and counts 65,536 events, then one more after the
queue is free. A normal page flips a mode a few times: no case of the probes (`vtt-tracks.json`) changes.

**Two more bounds of the same class (review fixes).** Two more script loops grew a queue of the text track
code without bound, found by the review of the step:

- *`enter` and `exit` events of cues.* A loop that moves the start of an active cue (`cue.startTime = ...`)
  queued one `enter` for each move in `MediaTracks::pending`: 1,408 MiB for 12 million moves. At most 65,536
  (`MAX_PENDING_CUE_EVENTS`) plus two for each cue of the element's tracks wait now (one update gives a cue at
  most an `enter` and an `exit`, so 100,000 cues that enter at once keep every event: the test
  `a_hundred_thousand_cues_with_one_start_enter_in_one_update` of step 4b failed with a flat 65,536 in the
  orchestrator's check); the others are dropped with one `warn!` for each media element. What a page loses:
  the `enter` and `exit` events past that limit within one task. What stays right:
  the flags of the cues, `activeCues` and the next boundary (they are state, not events), and `cuechange`
  (each track that lost an event is noted and still gets its `cuechange`).
- *`addtrack` and `removetrack` events.* A loop that adds and removes `track` elements queued one event of
  the list for each (`TrackTask::ListEvent`): 1,191 MiB for 1 million rounds. At most 65,536 of both kinds
  (`MAX_QUEUED_LIST_EVENTS`, one count for the two) wait for each media element; the others are dropped with
  one `warn!`. A dropped `removetrack` still forgets its track record. A page loses the events past the
  bound; `textTracks` stays right.

Tests: `a_flood_of_track_elements_queues_a_bounded_number_of_list_events` and (media build)
`a_flood_of_cue_retimes_queues_a_bounded_number_of_enter_events` in `crates/engine/tests/vtt_tracks.rs`; the
cases `vtt-list-events-flood` and `vtt-cue-retime-flood` of the hostile set.

**Descriptions of the cases.** The review found cases whose description claimed more than the page checks.
The descriptions and `docs/testing.md` now say what each page checks: `fullscreen-request-loop` (one request
succeeded, two `fullscreenchange` events, the timer; the queue bounds are tested in `fullscreen_hostile.rs`),
`fullscreen-nested-frames` (the clicks and the timer only), `fullscreen-removed-in-handler` (no fullscreen
element, the clicks, at most two requests that never settled), `mse-many-object-urls` (the URL limit; the
65,536 records are proved by the warning in the log), `mse-segment-that-never-ends` (the one-byte appends
only end with `update`; the quota is reached by the audio part), `mse-hostile-boxes` (the nested `moov` may
end `update` or `error`), `mse-tiny-frames` (the frames that `buffered` counts equal the limit of 1,000,000).

**Not covered, for the backlog.** The cases check the counts and the state that the page reads; they do not
read the display or the pipeline's thread counts after the element leaves the document.

## Implementation notes (M15 step 7b2)

The exit test of M15: each of the 12 works items against its tests (`crates/automation/tests/m15_exit.rs`, one
module per item; the map is in its module docs and `docs/testing.md` "M15 exit test (step 7b2)"), the gaps
filled, the other targets with JavaScript on and off, and the build without media.

**A nondeterministic test.** `the_settings_menu_and_the_mute_button_give_chromiums_states` failed in about 2 of 3
runs alone (also at 6b0cf50): in the group "speed submenu" swb lacked the `div.media-menu-radio-item
data-highlighted=None` change. The page's `pointerenter` that moves the highlight from the first item (focus) to
the item under the still pointer came only when something asked for a hover update: a transition that moves the
submenu under the pointer asks for none (the backlog line of step 6a), so in swb the update came from the page's
analytics request `POST /ph/i/v0/e/` (the fixture lacks it; the page retries it by a timer, one try completes
at 13.0 s of page time in this scenario). A completion asks for a hover update (`note_hover_stale`), but only
when `Page::process_network` handles it (it checks `changed`); the loops that wait for completions
(`Page::accept_completion` in the event loop's blocking wait and in the media wait) dropped the result. Whether
the completion was queued when `pump` looked (real time of a worker thread) or came during a wait decided it.
Fix: `accept_completion` notes the stale hover itself when the completion changed something (the test passed 12
of 12 runs alone, 3 s each, and again in the whole binary). The match with Chromium in this group is still
a coincidence (Chromium has no such request and sends the `pointerenter` about 80 ms after the submenu opens);
the comment of the test says so. An engine test of the completion path was tried and dropped: the virtual clock
stands still while a request is in flight, so a test could not tell the paths apart (the hero's wait is the media
wait).

**Gaps filled** (Chromium runs of `tools/player/steps/{digits,time,volume,fullscreen-exit}.json`, three each
without picture-in-picture, equal except the `readyState` of one `resize` in `digits`; the first view is the first
group of `menus`):
- item 1: `the_first_view_has_chromiums_state`: the video (960 x 540, `readyState` 4, `[0, 3.962]`), the controls'
  rectangle, the poster, the preview, the time display `0:00` and `-0:35`, the menu entries equal Chromium's;
- item 2: `the_volume_slider_gives_chromiums_states` (the slider opens with the mute button, a click sets 0.5 and
  unmutes, a drag sets 0.9, `volumechange` events equal), `the_time_display_follows_the_playhead_by_chromiums_rule`
  (the display shows the whole seconds of the playhead of the last `timeupdate`, so it lags by up to 0.26 s: the
  rule holds in all 22 of Chromium's rows and in swb's nine groups);
- item 4: `the_fullscreen_button_leaves_fullscreen_as_in_chromium` (the button leaves, also after `f` entered);
- item 5: `every_digit_seeks_to_its_tenth_as_in_chromium` (the digits 1 to 9 and 0; the keys test had 5, 9, 0),
  `the_keys_of_the_player_are_in_the_scenarios` (the 17 keys and the digits);
- item 11: `every_case_of_the_probe_files_has_an_answer_and_a_test` (14 files, 121 cases);
- item 12: `the_new_scenarios_have_no_console_error`; `without_media_the_player_shows_its_error_dialog` (default build:
  `isTypeSupported` false, `loadstart` then `error` code 4, Chromium's dialog).

**Verdicts.** Met: 1, 3, 4 (the GUI's window and Escape checked by hand on Xvfb in step 5, not by a test), 6,
12 (scores below). Met with departures (each in its test, with its backlog line):
2 (the playhead after a seek is a jump, not a time: the virtual clock has no decode lag; `data-highlighted=pointer`
under a still pointer, backlog of step 6a), 5 (`i`: picture-in-picture is unavailable; `>` and `<` set
`playbackRate` while the playback stays at rate 1, backlog of M14), 7 (the times of the events up to 130 ms earlier,
the playhead after a stall 3.879 s against Chromium's 3.968 s, `endOfStream()` 4 s earlier, backlog of step 6b),
11 (the worker case; two cases run by another test; the row departures of the tests: picture-in-picture names,
`screen.orientation.lock`, `visualViewport`, `outerWidth` in fullscreen, a focus ring, the blur of a closed
dialog's button, the serialization of a processing instruction in 2 rows). Missed: 8 (25 to 35 frames dropped in
28 s while the quality menu opens and closes; no stall, no wrong size, no audio gap), 9 (`media - video` 74 to 82
ms over the stream and after seeks, 106 to 118 ms after quality choices, against 41.7 ms), 10 (the 2160p peak,
+634 to +646 MiB above the page against 600, and the same dropped frames; every other budget and the hostile set
pass). The misses have their causes and backlog lines in the roadmap backlog, "Media and memory" (M15 step
7c1).

**Scores.** JavaScript off (`just compare`, default release build): no score below `fixtures/scores.json`
(ars-technica pixels 0.9992, craigslist-posting 0.9995, senko-net 0.9990, wikipedia-web-browser 0.9978/0.9949; the
others equal). JavaScript on (`swbtools compare --js --all`, default build): equal to the M14 end (2a40d32) for
ars-technica (0.9956, 0.9980), bbc (1.0000, 0.9978), craigslist-posting (1.0000, 0.9994), github-swb (1.0000,
0.9987), hacker-news (1.0000, 0.9986), osm-zagreb (1.0000, 0.9982), senko-net (1.0000, 0.9990),
wikipedia-web-browser (0.9991, 0.9979), onefm-chilloutlounge (0.9911, 0.9993); craigslist-search (not a target) is 0.0000 and
0.8754, as at the M14 end. Target 9 with media (`--features media`):
`videojs` geometry 0.9300, size 0.9524, relative 0.9440, pixels 0.9986; `videojs-player` 0.9300, 0.9524, 0.9440,
0.9987 (M14 end: 0.8852 and 0.8849). The 9 missing elements are the picture-in-picture button and its icon
(the one expected departure). In the default build the same fixtures give geometry 0.9300 and pixels 0.8849
(`videojs`, the error dialog over the hero) and 0.9323 (`videojs-player`).
