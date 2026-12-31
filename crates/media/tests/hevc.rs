//! HEVC video through the decoders of macOS (ADR 0209): frames at paused
//! times against Chrome 159's pixels, the order of the pictures, a seek to a
//! picture whose neighbours need earlier ones, and damaged data.
#![cfg(all(feature = "ffmpeg", target_os = "macos"))]

mod common;

use common::recorded::{
    BLUE, GREEN, RED, Recorded, YELLOW, damaged_copies_end, frames_are_chromes, times_when_full,
};
use common::{open, rgb};
use swb_media::Codec;

/// Recordings of Chrome (`hvc1` and `hev1`, whose parameter sets come with the
/// samples too; Matroska with start codes).
const RECORDED: [Recorded; 3] = [
    Recorded {
        name: "mp4-hevc.mp4",
        size: (320, 240),
        frames: [
            (50, 0, RED),
            (350, 304, RED),
            (650, 610, GREEN),
            (950, 916, GREEN),
            (1250, 1223, BLUE),
            (1550, 1530, BLUE),
            (1850, 1842, YELLOW),
            (2150, 2047, YELLOW),
        ],
    },
    Recorded {
        name: "mp4-hevc-hev1.mp4",
        size: (320, 240),
        frames: [
            (50, 0, RED),
            (350, 306, RED),
            (650, 612, GREEN),
            (950, 916, GREEN),
            (1250, 1221, BLUE),
            (1550, 1527, BLUE),
            (1850, 1832, YELLOW),
            (2150, 2140, YELLOW),
        ],
    },
    Recorded {
        name: "mkv-hevc.mkv",
        size: (320, 240),
        frames: [
            (50, 0, RED),
            (350, 306, RED),
            (650, 612, GREEN),
            (950, 920, GREEN),
            (1250, 1227, BLUE),
            (1550, 1535, BLUE),
            (1850, 1840, YELLOW),
            (2150, 2145, YELLOW),
        ],
    },
];

const TENTHS: [(i64, i64, [u8; 3]); 8] = [
    (50, 0, RED),
    (350, 300, RED),
    (650, 600, GREEN),
    (950, 900, GREEN),
    (1250, 1200, BLUE),
    (1550, 1500, BLUE),
    (1850, 1800, YELLOW),
    (2150, 2100, YELLOW),
];

/// Files of the encoder of macOS: pictures that come before one that is shown
/// earlier, and a second access point (CRA) with RASL pictures.
const ENCODED: [Recorded; 2] = [
    Recorded {
        name: "mp4-hevc-open-gop.mp4",
        size: (320, 240),
        frames: TENTHS,
    },
    Recorded {
        name: "mp4-hevc-10bit-322x242.mp4",
        size: (322, 242),
        frames: TENTHS,
    },
];

#[test]
fn hevc_frames_have_chromes_times_and_colors() {
    frames_are_chromes(&RECORDED, &Codec::Hevc, [3, 3, 3]);
    // Limited range: the conversion of ADR 0047 section 9 gives the yellow a
    // blue of 10, and Chrome's on this system 1.
    frames_are_chromes(&ENCODED, &Codec::Hevc, [3, 3, 10]);
}

/// The decoder of the system gives the pictures in the order of the file.
#[test]
fn pictures_come_in_the_order_of_their_times() {
    let tenths: Vec<i64> = (0..24).map(|i| i * 100_000).collect();
    for file in ENCODED {
        assert_eq!(times_when_full(file.name), tenths, "{}", file.name);
    }
}

/// The second access point is the picture at 1.2 s. The three before it come
/// after it in the file and need pictures of the first group: after a seek to
/// it they are left out.
#[test]
fn a_seek_to_an_open_group_leaves_its_leading_pictures_out() {
    let mut file = open("mp4-hevc-open-gop.mp4").expect("the file opens");
    for (at, first) in [(1_200_000, 1_200_000), (0, 0), (1_350_000, 1_300_000)] {
        file.seek(at).expect("seeks");
        let frame = file.next_video_frame().expect("decodes").expect("a frame");
        assert_eq!(frame.pts_us, Some(first));
        let field = rgb(&frame.image, 240, 60).expect("inside");
        assert_eq!(field[2] > 180, first > 0, "{at}: {field:?}");
    }
}

#[test]
fn damaged_hevc_ends() {
    let names: Vec<&str> = RECORDED.iter().chain(&ENCODED).map(|f| f.name).collect();
    damaged_copies_end(&names, 60);
}
