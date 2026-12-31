# ADR 0207: AV1 video

- Status: accepted
- Date: 2026-12-31
- Updates: ADR 0047 (section 1: a new decoder needs an update), ADR 0055 (the crate `re_rav1d`)

## Context

The video of the product on github.com did not play: it is AV1 in MP4, as many videos of today's sites are (the video of its first screen is HEVC: ADR 0209). The FFmpeg build of ADR 0047 has the MP4 and Matroska demuxers but no AV1 decoder,
because FFmpeg has none of its own for software; it wraps libdav1d or libaom, which would be another C library in the build. swb
has an AV1 decoder since ADR 0055: `re_rav1d`, the Rust port of dav1d, for AVIF images.

## Decision

1. **`re_rav1d` decodes AV1 video** (`crates/media/src/av1.rs`), with FFmpeg's demuxers before it and FFmpeg's scaler after it. `VideoDecoder` holds either decoder, so the
   pipeline, the seeks, the budgets and the colors stay as they are. No new library comes in.
2. **The pictures stay in the decoder's planes until they are painted.** `swb-media-ffi` has two new functions: the bytes of a packet, and a frame made from a copy of planes
   (8, 10 and 12 bits; gray, 4:2:0, 4:2:2, 4:4:4, and G, B, R for the identity matrix), whose sizes the C side checks. A frame that is dropped or lies before the target of a seek is
   never copied.
3. **One question for each packet.** dav1d's frame threads overlap only if the caller asks for a picture once for each packet that it sends: a second question waits for the frames in work.
   `Av1Decoder::receive` says "needs input" without asking then.
4. **Threads and limits** are those of ADR 0047 (sections 6 and 11): one thread below 1280 x 720, up to 8 above, 2 above 4K; the pixel limit goes to the decoder, which refuses a larger
   frame before it allocates it.
5. **Robustness.** Empty packets never reach the decoder (ADR 0055 section 1), and `catch_unwind` around each call makes an error of a panic in the Rust side of its interface. The decode
   itself is behind functions with the interface of C, which a panic does not cross: a panic there would end the process, or on a thread of the decoder leave the video's thread waiting for good
   (the watchdog of the pipeline fails the element after 10 s, ADR 0047 section 11, but the thread and its memory stay). 72,000 damaged files caused neither (`SWB_VIDEO_DAMAGE`). To contain such a panic, the
   crate must be patched or the decoder run in a process of its own (backlog).
6. **NEON on macOS.** The feature `asm` of the crate is on for `aarch64-apple-darwin`: its hand-written code needs only the C compiler there. A textured video of 1920 x 1080 that Chrome recorded (5.7 Mbit/s) takes 1.9 ms a frame with it and 13 ms without (8 threads), or 12.5 ms and 64 ms of processor time. On x86-64 it needs `nasm` at every build, and it stays off on
   Linux. AVIF images use the same code.
7. **`canPlayType`** follows Chrome 159 for the strings `av01.P.LLT.DD…` (54 strings in 7 containers): `probably` in `video/mp4`, `video/webm` and `video/x-matroska`, nothing elsewhere.
   **`MediaSource.isTypeSupported` stays `false`** for AV1: swb's byte stream parser reads H.264 only, and a site that chooses the codec by itself, such as YouTube, would send AV1, which costs more of the
   processor than H.264.

8. **Packets outside of an edit list** are decoded and their frames dropped, as FFmpeg's decoders and Chrome do. The mark travels in the `offset` of the packet's data, which the decoder hands on to
   the picture.
9. **The sequence header** comes from the packets, not from the container's `av1C`: MP4 and Matroska both require one in every packet that a seek can go to.

## Consequences

- The AV1 video of github.com (3840 x 2070) loads and plays. Three files that Chrome recorded show the frames of Chrome at 8 paused times each, within 3 levels.
- Media builds link `re_rav1d` also where no AVIF code runs; it was in every build already.
- Eight reference pictures and one for each frame in work stay in the decoder, as with VP9. The budget of ADR 0047 section 11 counts the pictures that wait to be shown, for every codec.
- Without `asm` (Linux) a video of 1080p may drop frames; it was not measured there.
- AV1 in Media Source Extensions needs the `av01` sample entry and `av1C` in the segment parser (backlog).
