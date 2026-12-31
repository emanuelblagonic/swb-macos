//! Videos of 24 frames in 2.4 s against the pixels of Chrome at paused times,
//! and damaged copies of them. The left upper quarter is white and the right
//! lower one gray; the other two have the color of the time: red, green, blue
//! and yellow for 0.6 s each.

use std::path::PathBuf;
use std::time::Instant;

use swb_media::{Codec, Demux, FileSource, MediaFile, MemorySource, Receive};

use super::{decode_all, fixture, fixture_bytes, open, rgb};

pub(crate) const RED: [u8; 3] = [192, 0, 0];
pub(crate) const GREEN: [u8; 3] = [0, 160, 0];
pub(crate) const BLUE: [u8; 3] = [0, 0, 192];
pub(crate) const YELLOW: [u8; 3] = [192, 192, 0];
const WHITE: [u8; 3] = [255, 255, 255];
const GRAY: [u8; 3] = [128, 128, 128];

/// The size of a file and, for each time that was sought, the time of the
/// frame in milliseconds and the color of its right upper quarter (measured
/// with `requestVideoFrameCallback` and `getImageData`).
pub(crate) struct Recorded {
    pub(crate) name: &'static str,
    pub(crate) size: (u32, u32),
    pub(crate) frames: [(i64, i64, [u8; 3]); 8],
}

/// Seeks to each time of each file and compares the frame with Chrome's,
/// each channel within `within` levels.
pub(crate) fn frames_are_chromes(files: &[Recorded], codec: &Codec, within: [u8; 3]) {
    for Recorded { name, size, frames } in files {
        let mut file = open(name).expect("the file opens");
        let info = file.info();
        let video = info.video.as_ref().expect("a video track");
        assert_eq!((&video.codec, video.natural_size), (codec, *size));
        let start = info.start_us.unwrap_or(0);
        for (at, time, color) in frames {
            file.seek(start + at * 1000).expect("seeks");
            let frame = file.next_video_frame().expect("decodes").expect("a frame");
            let pts = frame.pts_us.expect("a time") - start;
            assert!((pts - time * 1000).abs() <= 1000, "{name} {at}: {pts}");
            let (w, h) = (frame.image.width(), frame.image.height());
            assert_eq!((w, h), *size, "{name} {at}");
            for ((x, y), want) in [
                ((w / 4, h / 4), WHITE),
                ((w * 3 / 4, h / 4), *color),
                ((w * 3 / 4, h * 3 / 4), GRAY),
                ((w / 4, h * 9 / 10), *color),
            ] {
                let got = rgb(&frame.image, x, y).expect("inside");
                let near = got
                    .iter()
                    .zip(want)
                    .zip(within)
                    .all(|((a, b), within)| a.abs_diff(b) <= within);
                assert!(near, "{name} {at} ({x}, {y}): {got:?}, {want:?}");
            }
        }
    }
}

/// The times of the frames for a caller that asks for frames only when the
/// decoder takes no more packets.
pub(crate) fn times_when_full(name: &str) -> Vec<i64> {
    let source = FileSource::open(fixture(name)).expect("the file");
    let mut demux = Demux::open(Box::new(source)).expect("opens");
    let mut decoder = demux.video_decoder().expect("a decoder").expect("a track");
    let mut times = Vec::new();
    while let Some(packet) = demux.read().expect("reads") {
        while !decoder.send(&packet).expect("sends") {
            if let Receive::Ready(frame) = decoder.receive().expect("decodes") {
                times.push(frame.pts_us().expect("a time"));
            }
        }
    }
    decoder.finish().expect("finishes");
    while let Receive::Ready(frame) = decoder.receive().expect("decodes") {
        times.push(frame.pts_us().expect("a time"));
    }
    times
}

/// Decodes copies of the files with wrong bytes: each ends with an error or
/// gives frames; none stops the process or hangs. `SWB_VIDEO_DAMAGE=n` damages
/// each file n times (a one-off stress run), and `SWB_VIDEO_DAMAGE_FILE=path`
/// writes each copy there before its decode: a run that dies leaves the copy
/// that did it, and one that takes longer than 2 s stays beside it.
pub(crate) fn damaged_copies_end(names: &[&str], rounds: u32) {
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    let mut random = move |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        usize::try_from(state % below as u64).unwrap_or(0)
    };
    let rounds = std::env::var("SWB_VIDEO_DAMAGE")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(rounds);
    let kept = std::env::var_os("SWB_VIDEO_DAMAGE_FILE").map(PathBuf::from);
    let (mut whole, mut failed) = (0, 0);
    for name in names {
        let good = fixture_bytes(name);
        for _ in 0..rounds {
            let mut bytes = good.clone();
            for _ in 0..=random(4) {
                let at = random(bytes.len());
                bytes[at] = u8::try_from(random(256)).unwrap_or(0);
            }
            if random(8) == 0 {
                bytes.truncate(random(good.len()));
            }
            if let Some(path) = &kept {
                std::fs::write(path, &bytes).expect("writes the copy");
            }
            let started = Instant::now();
            let ended = MediaFile::open(Box::new(MemorySource::new(bytes)))
                .and_then(|mut file| decode_all(&mut file));
            if let Some(path) = &kept
                && started.elapsed().as_secs() >= 2
            {
                let slow = path.with_extension(format!("{}", whole + failed));
                std::fs::copy(path, slow).expect("keeps the copy");
                eprintln!(
                    "{name}: {:?}, {:?}",
                    started.elapsed(),
                    ended.as_ref().err()
                );
            }
            if ended.is_ok() {
                whole += 1;
            } else {
                failed += 1;
            }
        }
    }
    assert!(whole > 0 && failed > 0, "{whole} played, {failed} failed");
}
