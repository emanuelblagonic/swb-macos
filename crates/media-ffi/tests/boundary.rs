//! The checks of the boundary: limits (`max_pixels`, `max_streams`), bad
//! arguments (stream indices, buffer sizes), and frames that outlive their
//! decoder (ADR 0047 sections 4 and 11).
#![cfg(feature = "ffmpeg")]

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};

use swb_media_ffi::ffmpeg::{
    Chroma, CodecId, Decoder, Demuxer, DemuxerLimits, Frame, Input, MAX_CONFIG_BYTES,
    MAX_PACKET_BYTES, Packet, PacketTiming, PlaneLayout, Received, Resampler, Scaler, Sent,
    StreamKind, YuvMatrix,
};

struct FileInput(File, u64);

impl Input for FileInput {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }

    fn seek(&mut self, pos: u64) -> io::Result<u64> {
        self.0.seek(SeekFrom::Start(pos))
    }

    fn size(&mut self) -> Option<u64> {
        Some(self.1)
    }
}

const LIMITS: DemuxerLimits = DemuxerLimits {
    max_streams: 16,
    probe_bytes: 5_000_000,
    max_analyze_us: 5_000_000,
};

fn open(name: &str, limits: &DemuxerLimits) -> Result<Demuxer, swb_media_ffi::ffmpeg::Error> {
    let path = format!("{}/../../fixtures/media/{name}", env!("CARGO_MANIFEST_DIR"));
    let file = File::open(path).expect("the test media are in fixtures/media");
    let size = file.metadata().expect("metadata").len();
    Demuxer::open(Box::new(FileInput(file, size)), limits)
}

fn video_stream(d: &Demuxer) -> usize {
    d.streams()
        .iter()
        .position(|s| s.kind == StreamKind::Video)
        .expect("a video stream")
}

/// Decodes the first frame of `stream`.
fn first_frame(d: &mut Demuxer, dec: &mut Decoder, stream: usize) -> Result<Frame, String> {
    loop {
        match dec.receive().map_err(|e| e.to_string())? {
            Received::Frame(f) => return Ok(f),
            Received::Ended => return Err("ended".to_owned()),
            Received::NeedsInput => {}
        }
        match d.read().map_err(|e| e.to_string())? {
            Some(p) if p.info().stream == stream => {
                if dec.send(Some(&p)).map_err(|e| e.to_string())? == Sent::Full {
                    return Err("full".to_owned());
                }
            }
            Some(_) => {}
            None => {
                dec.send(None).map_err(|e| e.to_string())?;
            }
        }
    }
}

#[test]
fn max_pixels_stops_larger_frames() {
    let mut d = open("mp4-h264-high-aac.mp4", &LIMITS).expect("opens");
    let v = video_stream(&d);
    let mut large = d.decoder(v, 1, 8192 * 4352).expect("the decoder opens");
    let frame = first_frame(&mut d, &mut large, v).expect("a frame");
    let info = frame.video().expect("video");
    assert_eq!((info.width, info.height), (320, 240));

    let mut d = open("mp4-h264-high-aac.mp4", &LIMITS).expect("opens");
    // The decoder fails at the open (the stream's size) or at the first
    // frame.
    if let Ok(mut small) = d.decoder(v, 1, 320 * 240 - 1) {
        assert!(first_frame(&mut d, &mut small, v).is_err());
    }
}

#[test]
fn max_streams_bounds_the_streams() {
    let one = DemuxerLimits {
        max_streams: 1,
        ..LIMITS
    };
    // FFmpeg's demuxers either fail or keep the first streams.
    for name in [
        "mp4-h264-high-aac.mp4",
        "webm-vp8-vorbis.webm",
        "mka-pcm-17-streams.mka",
    ] {
        if let Ok(d) = open(name, &one) {
            assert!(d.streams().len() <= 1, "{name}");
        }
    }
}

/// FFmpeg's context refuses a second resource, so a container cannot make
/// swb open a file or a URL (ADR 0047 section 11). No enabled demuxer asks
/// for one with swb's options (the MOV demuxer needs `enable_drefs`), so the
/// refusal is checked on the context directly. The build has no protocols,
/// so FFmpeg's default would fail as well: the check is for swb's own error.
#[test]
fn the_demuxer_refuses_to_open_a_second_resource() {
    for name in ["mp4-h264-high-aac.mp4", "webm-vp8-vorbis.webm", "mp3.mp3"] {
        let d = open(name, &LIMITS).expect("opens");
        assert!(d.refuses_second_resource(), "{name}");
    }
}

#[test]
fn bad_arguments_are_errors() {
    let mut d = open("webm-vp8-vorbis.webm", &LIMITS).expect("opens");
    assert!(d.decoder(99, 1, 0).is_err());
    assert!(d.decoder(usize::MAX, 1, 0).is_err());
    assert!(d.seek(99, 0).is_err());
    assert!(
        d.select(Some(99), None).is_ok(),
        "unknown indices discard all"
    );

    let mut d = open("webm-vp8-vorbis.webm", &LIMITS).expect("opens");
    let v = video_stream(&d);
    let mut dec = d.decoder(v, 1, 0).expect("the decoder opens");
    let frame = first_frame(&mut d, &mut dec, v).expect("a frame");
    let mut scaler = Scaler::new().expect("a scaler");
    let mut small = vec![0u8; 320 * 4 * 239];
    assert!(
        scaler
            .rgba(
                &frame,
                YuvMatrix::Bt601,
                false,
                (320, 240),
                &mut small,
                320 * 4
            )
            .is_err()
    );
    let mut buf = vec![0u8; 320 * 4 * 240];
    assert!(
        scaler
            .rgba(
                &frame,
                YuvMatrix::Bt601,
                false,
                (320, 240),
                &mut buf,
                319 * 4
            )
            .is_err()
    );
    assert!(
        scaler
            .rgba(&frame, YuvMatrix::Bt601, false, (0, 240), &mut buf, 0)
            .is_err()
    );
    scaler
        .rgba(
            &frame,
            YuvMatrix::Bt601,
            false,
            (320, 240),
            &mut buf,
            320 * 4,
        )
        .expect("converts");
    // A video frame is no audio frame.
    let mut resampler = Resampler::new(48_000, 2).expect("a resampler");
    let mut out = Vec::new();
    assert!(resampler.convert(Some(&frame), &mut out).is_err());
    assert_eq!(out.len(), 0);
    assert!(Resampler::new(48_000, 9).is_err());
    assert!(Resampler::new(0, 2).is_err());
}

/// `swscale` writes only the rows of the destination: the bytes after the
/// last row stay as they were (the sanitizers do not see FFmpeg's writes).
/// Without the scratch buffer for widths that are not a multiple of 64, the
/// 8-bit 4:2:0 and 4:2:2 files overrun the destination by up to 60 bytes (M14
/// feature 7a, fix round 2).
#[test]
fn the_conversion_stays_in_its_buffer() {
    for (name, w, h) in [
        ("webm-vp9-321x241.webm", 321u32, 241u32),
        ("webm-vp8-321x241.webm", 321, 241),
        ("webm-vp8-321x240.webm", 321, 240),
        ("webm-vp8-320x241.webm", 320, 241),
        ("mp4-h264-high-aac.mp4", 320, 240),
        ("mp4-h264-fullrange-bt709.mp4", 320, 240),
        ("mp4-h264-854x480.mp4", 854, 480),
        ("mp4-h264-322x242.mp4", 322, 242),
        ("mp4-h264-322x242-444.mp4", 322, 242),
        ("mp4-h264-322x242-422.mp4", 322, 242),
        ("mp4-h264-322x242-10bit.mp4", 322, 242),
        ("mp4-h264-untagged-bt709-1920x1080.mp4", 1920, 1080),
    ] {
        let mut d = open(name, &LIMITS).expect("opens");
        let v = video_stream(&d);
        let mut dec = d.decoder(v, 1, 0).expect("the decoder opens");
        let frame = first_frame(&mut d, &mut dec, v).expect("a frame");
        let stride = w as usize * 4;
        let size = stride * h as usize;
        for (matrix, full) in [(YuvMatrix::Bt601, false), (YuvMatrix::Bt709, true)] {
            let mut buf = vec![0xABu8; size + 256];
            Scaler::new()
                .expect("a scaler")
                .rgba(&frame, matrix, full, (w, h), &mut buf, stride)
                .expect("converts");
            assert!(buf[size..].iter().all(|b| *b == 0xAB), "{name}");
            assert!(buf[..size].chunks(4).all(|p| p[3] == 255), "{name}");
        }
    }
}

/// The planes of a picture of one color, with padded strides, whose padding has
/// another value.
fn planes_of(layout: &PlaneLayout, color: [u16; 3]) -> Vec<(Vec<u8>, usize)> {
    let count = if layout.chroma == Chroma::None { 1 } else { 3 };
    let half = |v: u32, is: bool| if is { v.div_ceil(2) } else { v } as usize;
    (0..count)
        .map(|i| {
            let half_width = i > 0 && matches!(layout.chroma, Chroma::Half | Chroma::HalfWidth);
            let width = half(layout.width, half_width);
            let rows = half(layout.height, i > 0 && layout.chroma == Chroma::Half);
            let bytes = if layout.bits > 8 { 2 } else { 1 };
            let stride = width * bytes + 10;
            let mut plane = vec![0x33; stride * rows - 10];
            for row in plane.chunks_mut(stride) {
                for sample in row[..width * bytes].chunks_mut(bytes) {
                    sample.copy_from_slice(&color[i].to_ne_bytes()[..bytes]);
                }
            }
            (plane, stride)
        })
        .collect()
}

fn from_planes(layout: &PlaneLayout, planes: &[(Vec<u8>, usize)]) -> Option<Frame> {
    let planes: Vec<_> = planes.iter().map(|(p, s)| (p.as_slice(), *s)).collect();
    Frame::from_planes(layout, &planes).ok()
}

/// Every layout and depth of a picture of the AV1 decoder has the color of its
/// planes, also with odd sizes (ADR 0207).
#[test]
fn frames_from_planes_have_their_colors() {
    // Limited range, BT.601: a red, and a gray of the same luma.
    const RED: ([u16; 3], [u8; 3]) = ([81, 90, 240], [254, 0, 0]);
    const GRAY: ([u16; 3], [u8; 3]) = ([81, 0, 0], [76, 76, 76]);
    // The planes are green, blue and red, in full range.
    const RGB: ([u16; 3], [u8; 3]) = ([10, 200, 90], [90, 10, 200]);
    for (chroma, (color, want), full) in [
        (Chroma::None, GRAY, false),
        (Chroma::Half, RED, false),
        (Chroma::HalfWidth, RED, false),
        (Chroma::Full, RED, false),
        (Chroma::Rgb, RGB, true),
    ] {
        for bits in [8u32, 10, 12] {
            for (width, height) in [(64, 48), (33, 17), (1, 1)] {
                let layout = PlaneLayout {
                    width,
                    height,
                    chroma,
                    bits,
                };
                let planes = planes_of(&layout, color.map(|c| c << (bits - 8)));
                let frame = from_planes(&layout, &planes).expect("a frame");
                let info = frame.video().expect("a video frame");
                assert_eq!((info.width, info.height), (width, height));
                let mut buf = vec![0; (width * height * 4) as usize];
                Scaler::new()
                    .expect("a scaler")
                    .rgba(
                        &frame,
                        YuvMatrix::Bt601,
                        full,
                        (width, height),
                        &mut buf,
                        width as usize * 4,
                    )
                    .expect("converts");
                for pixel in buf.chunks(4) {
                    let far = pixel.iter().zip(want).map(|(a, b)| a.abs_diff(b)).max();
                    assert!(
                        far <= Some(2) && pixel[3] == 255,
                        "{layout:?}: {pixel:?}, {want:?}"
                    );
                }
            }
        }
    }
}

/// Planes that are too short for their layout are refused and never read.
#[test]
fn planes_shorter_than_their_layout_are_errors() {
    let layout = PlaneLayout {
        width: 33,
        height: 17,
        chroma: Chroma::Half,
        bits: 10,
    };
    let good = planes_of(&layout, [0; 3]);
    assert!(from_planes(&layout, &good).is_some());
    for plane in 0..3 {
        let mut short = good.clone();
        short[plane].0.pop();
        assert!(from_planes(&layout, &short).is_none(), "plane {plane}");
        let mut narrow = good.clone();
        narrow[plane].1 = 33;
        assert!(from_planes(&layout, &narrow).is_none(), "stride {plane}");
        let mut empty = good.clone();
        empty[plane].0.clear();
        assert!(from_planes(&layout, &empty).is_none(), "empty {plane}");
    }
    assert!(from_planes(&layout, &good[..2]).is_none());
    for (width, height, bits) in [(0, 17, 10), (33, 0, 10), (33, 17, 9), (u32::MAX, 17, 10)] {
        let bad = PlaneLayout {
            width,
            height,
            bits,
            ..layout
        };
        assert!(from_planes(&bad, &good).is_none(), "{bad:?}");
    }
}

/// A scaler that is reused for another destination size, matrix or range
/// gives what a new scaler gives (the coefficients are set again).
#[test]
fn a_reused_scaler_follows_its_parameters() {
    let mut d = open("mp4-h264-high-aac.mp4", &LIMITS).expect("opens");
    let v = video_stream(&d);
    let mut dec = d.decoder(v, 1, 0).expect("the decoder opens");
    let frame = first_frame(&mut d, &mut dec, v).expect("a frame");
    let convert = |scaler: &mut Scaler, matrix, full, (w, h): (u32, u32)| {
        let mut buf = vec![0u8; (w * h * 4) as usize];
        scaler
            .rgba(&frame, matrix, full, (w, h), &mut buf, w as usize * 4)
            .expect("converts");
        buf
    };
    let mut reused = Scaler::new().expect("a scaler");
    let steps = [
        (YuvMatrix::Bt709, false, (320, 240)),
        (YuvMatrix::Bt709, false, (160, 120)),
        (YuvMatrix::Bt709, false, (320, 240)),
        (YuvMatrix::Bt601, false, (320, 240)),
        (YuvMatrix::Bt601, true, (320, 240)),
        (YuvMatrix::Bt601, true, (200, 100)),
    ];
    for (matrix, full, size) in steps {
        let got = convert(&mut reused, matrix, full, size);
        let fresh = convert(&mut Scaler::new().expect("a scaler"), matrix, full, size);
        assert!(got == fresh, "{matrix:?} {full} {size:?}");
    }
}

#[test]
fn frames_and_packets_outlive_their_owners() {
    let mut d = open("webm-vp9-opus.webm", &LIMITS).expect("opens");
    let v = video_stream(&d);
    let mut dec = d.decoder(v, 2, 0).expect("the decoder opens");
    let frame = first_frame(&mut d, &mut dec, v).expect("a frame");
    let packet = d.read().expect("reads").expect("a packet");
    drop(dec);
    drop(d);
    // On another thread, after the decoder and the demuxer are gone.
    let handle = std::thread::spawn(move || {
        let mut scaler = Scaler::new().expect("a scaler");
        let mut buf = vec![0u8; 320 * 4 * 240];
        scaler
            .rgba(
                &frame,
                YuvMatrix::Bt709,
                false,
                (320, 240),
                &mut buf,
                320 * 4,
            )
            .expect("converts");
        (packet.info().size, buf.chunks(4).all(|p| p[3] == 255))
    });
    let (size, opaque) = handle.join().expect("the thread runs");
    assert!(size > 0);
    assert!(opaque);
}

/// The payload of the first `name` box in `bytes` (a scan for its type,
/// enough for the test streams).
fn box_payload(bytes: &[u8], name: [u8; 4]) -> &[u8] {
    let at = bytes
        .windows(4)
        .position(|w| w == name)
        .expect("the box is there");
    let size = u32::from_be_bytes(bytes[at - 4..at].try_into().expect("4 bytes")) as usize;
    &bytes[at + 4..at - 4 + size]
}

fn mse_file(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/../../fixtures/media/mse/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(path).expect("the test streams are in fixtures/media/mse")
}

fn timing(pts: i64) -> PacketTiming {
    PacketTiming {
        pts: Some(pts),
        dts: Some(pts),
        duration: 40_000,
        key: true,
        timescale: 1_000_000,
    }
}

/// The decoders and packets of Media Source Extensions (ADR 0048 section
/// 6) check their arguments on both sides of the boundary: the size of the
/// configuration, the time scale, the thread count, empty and huge packets.
#[test]
fn decoders_from_configuration_check_their_arguments() {
    let init = mse_file("v-init.mp4");
    let avcc = box_payload(&init, *b"avcC");
    assert!(Decoder::from_config(CodecId::H264, avcc, 90_000, 1, 0).is_ok());
    assert!(Decoder::from_config(CodecId::H264, avcc, 0, 1, 0).is_err());
    assert!(Decoder::from_config(CodecId::H264, avcc, u32::MAX, 1, 0).is_err());
    assert!(Decoder::from_config(CodecId::H264, avcc, 90_000, 65, 0).is_err());
    assert!(Decoder::from_config(CodecId::H264, &[], 90_000, 1, 0).is_err());
    let huge = vec![1u8; MAX_CONFIG_BYTES + 1];
    assert!(Decoder::from_config(CodecId::H264, &huge, 90_000, 1, 0).is_err());
    // AAC-LC, 48 kHz, stereo.
    assert!(Decoder::from_config(CodecId::Aac, &[0x11, 0x90], 48_000, 1, 0).is_ok());

    assert!(Packet::from_bytes(&[], timing(0)).is_err());
    assert!(Packet::from_bytes(&vec![0u8; MAX_PACKET_BYTES + 1], timing(0)).is_err());
    let zero_scale = PacketTiming {
        timescale: 0,
        ..timing(0)
    };
    assert!(Packet::from_bytes(&[0, 0, 0, 1, 9], zero_scale).is_err());
    let negative = PacketTiming {
        duration: -1,
        ..timing(0)
    };
    assert!(Packet::from_bytes(&[0, 0, 0, 1, 9], negative).is_err());
    let unknown = PacketTiming {
        pts: None,
        dts: None,
        duration: 0,
        key: false,
        timescale: 1,
    };
    let p = Packet::from_bytes(&[1, 2, 3], unknown).expect("a packet");
    assert_eq!(
        (
            p.info().pts_us,
            p.info().duration_us,
            p.info().size,
            p.info().key
        ),
        (None, None, 3, false)
    );
    let p = Packet::from_bytes(&vec![7u8; MAX_PACKET_BYTES], timing(1_500_000)).expect("a packet");
    assert_eq!(
        (p.info().pts_us, p.info().size),
        (Some(1_500_000), MAX_PACKET_BYTES)
    );
    let ticks = PacketTiming {
        timescale: 90_000,
        ..timing(7_200)
    };
    let p = Packet::from_bytes(&[1], ticks).expect("a packet");
    assert_eq!(p.info().pts_us, Some(80_000));
}

/// Hostile configuration bytes and packets: the open fails, or the decoder
/// gives errors or no frames; nothing crashes (`just media-asan` runs this
/// with the sanitizers on the C side).
#[test]
fn hostile_configurations_and_packets_fail_cleanly() {
    let mut seed = 0x2545_f491_u32;
    let mut noise = |n: usize| -> Vec<u8> {
        (0..n)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed >> 24) as u8
            })
            .collect()
    };
    let init = mse_file("v-init.mp4");
    let avcc = box_payload(&init, *b"avcC").to_vec();
    let mut configs: Vec<(CodecId, Vec<u8>)> = vec![
        (CodecId::H264, vec![1]),
        (CodecId::H264, vec![0xff; 64]),
        (CodecId::H264, noise(300)),
        (CodecId::H264, avcc[..avcc.len() / 2].to_vec()),
        (CodecId::Aac, vec![0xff]),
        (CodecId::Aac, vec![0xff; 40]),
        (CodecId::Aac, noise(9)),
    ];
    // The real configuration, with packets of noise.
    configs.push((CodecId::H264, avcc));
    configs.push((CodecId::Aac, vec![0x11, 0x90]));
    for (codec, config) in configs {
        let Ok(mut dec) = Decoder::from_config(codec, &config, 1_000_000, 2, 1 << 20) else {
            continue;
        };
        for i in 0..20 {
            let data = noise(1 + i * 97);
            let packet = Packet::from_bytes(&data, timing(i as i64 * 40_000)).expect("a packet");
            let _ = dec.send(Some(&packet));
            while let Ok(Received::Frame(_)) = dec.receive() {}
        }
        let _ = dec.send(None);
        while let Ok(Received::Frame(_)) = dec.receive() {}
    }
}
