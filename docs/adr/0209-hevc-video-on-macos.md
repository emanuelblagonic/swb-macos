# ADR 0209: HEVC video through the decoders of macOS

- Status: accepted
- Date: 2026-12-31
- Updates: ADR 0047 (section 1: a new decoder needs an update; section 4: `unsafe` code of another library in `swb-media-ffi`)

## Context

The large video on the first screen of github.com is HEVC in MP4 (`hvc1`), and so are the videos that an iPhone records. Chrome plays them on a Mac because the system has the decoders; it has none
of its own. swb showed the poster.

FFmpeg has a HEVC decoder for software. swb does not use it:

- It is a large piece of C code that reads data from the network inside swb's process. The decoder of the system runs in a process of its own (`VTDecoderXPCService`).
- Hardware does the work on every Mac with Apple silicon: 4K costs 2.6 ms a frame and hardly any time of the processor.
- HEVC is covered by patents with license fees. The maker of the system has licensed the decoder that comes with it.

## Decision

1. **VideoToolbox decodes HEVC on macOS** (`crates/media/src/hevc.rs`), with FFmpeg's demuxers before it and FFmpeg's scaler after it, as for AV1 (ADR 0207). On other systems nothing changes:
   such a file does not open, as in Chromium on Linux without a decoder of the system.
2. **The binding is small** (`swb-media-ffi`, `csrc/videotoolbox.c`, only public API): open a session for parameter sets, decode a sample, copy the planes of a picture. The C side checks sizes and formats; no
   pointer of the system reaches Rust. The pixel format follows the subsampling and the depth of the stream (4:2:0, 4:2:2, 4:4:4; 8 and 10 bits), so the system converts no colors.
3. **swb puts the pictures in order.** A session gives the pictures in the order of the file. The sequence parameter set says how many of them can come before one that is shown earlier
   (`sps_max_num_reorder_pics`); that many wait, sorted by their times.
4. **A decode starts at an access point.** Samples before the first one are left out, and so are the pictures after it that need earlier ones (RASL, after a seek into an open group of pictures).
5. **Parameter sets** come from the configuration of the track (`hvcC`), and for `hev1` also from the samples. The system takes one sequence parameter set, so it gets the one that the slice of an access point names, with the
   sets that belong to it. A session takes changed sets while it runs (`VTDecompressionSessionCanAcceptFormatDescription`): it keeps the pictures that the next ones need. Only where it cannot take them, or where another format
   starts, a new session begins, which leaves the RASL pictures out. Matroska files that Chrome records have no configuration and start codes instead of lengths: their samples are rewritten.
6. **No decode without a time limit.** Some damaged streams make the decoder of the system run for ever, and the call that waits for it never returns (found by the stress test below). Each session has a queue on which its calls
   run; swb waits 5 s for a picture (the largest take 50 ms), then the video fails with `MEDIA_ERR_DECODE` and the session ends whenever its call does. The system has no way to
   stop it: `VTDecompressionSessionInvalidate` from another thread does not return either. While four such sessions run on, no new one is opened. So a page with four such files turns HEVC off until swb starts
   again; sessions that were open before can still add to the four. Opening and closing a session have no limit of their own: no damaged file made them wait.
7. **A session that the system ends** (after sleep, or when its process dies) is opened again at the next access point, up to three times without a picture between.
8. **Samples of 10 bits are rounded to 8** when they are copied: the scaler gives 8 bits anyway, and it takes three times as long for planes of 16-bit numbers. HDR videos have no tone mapping, as with VP9 and AV1.
9. **`canPlayType`** follows Chrome 159 on macOS for `hvc1.…` and `hev1.…` (107 strings): `probably` in `video/mp4` and `video/x-matroska` for the profiles 1 to 4 or streams compatible with them, whatever the level.
   **`MediaSource.isTypeSupported` stays `false`**, as for AV1: the parser of segments reads H.264 only (backlog). Chrome says `true`.

## Consequences

- github.com shows its video. The video of 2561 x 1726 px plays at its speed; swb uses 1.1 cores with
  it (4.5 to 5.2 before ADR 0212).
- Five files (`hvc1`, `hev1`, Matroska, an open group of pictures, 10 bits at 322 x 242) show the frames of Chrome 159 at 8 paused times each, within 3 levels. One color differs more: the blue of a saturated yellow in limited range is 10 in swb
  and 1 in Chrome, because of the coefficients of ADR 0047 section 9.
- A frame of 1920 x 1080 takes 1.2 ms to decode and 1.6 ms to convert, one of 3840 x 2160 2.6 ms and 6.4 ms, with 10 bits 2.5 ms and 9.2 ms.
- `SWB_VIDEO_DAMAGE=n` with the test `damaged_hevc_ends` decodes n damaged copies of each file; `SWB_VIDEO_DAMAGE_FILE` keeps the copies that take longer than 2 s. About one copy in a thousand has no answer; the rest end or play.
- The same binding could decode H.264, VP9 and AV1 with less work for the processor (backlog).
- Not supported: 12 bits, gray (4:0:0), the second layer of videos with an alpha channel or two views (the first layer shows).
