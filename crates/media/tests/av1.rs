//! AV1 video (ADR 0207): the frames of files that Chrome 159 recorded
//! (`MediaRecorder` over a canvas) at paused times against Chrome's pixels,
//! and damaged data.
#![cfg(feature = "ffmpeg")]

mod common;

use common::recorded::{
    BLUE, GREEN, RED, Recorded, YELLOW, damaged_copies_end, frames_are_chromes, times_when_full,
};
use common::{open, rgb};
use swb_media::Codec;

const FILES: [Recorded; 3] = [
    Recorded {
        name: "mp4-av1.mp4",
        size: (320, 240),
        frames: [
            (50, 0, RED),
            (350, 304, RED),
            (650, 608, GREEN),
            (950, 912, GREEN),
            (1250, 1216, BLUE),
            (1550, 1520, BLUE),
            (1850, 1823, YELLOW),
            (2150, 2128, YELLOW),
        ],
    },
    Recorded {
        name: "webm-av1.webm",
        size: (320, 240),
        frames: [
            (50, 0, RED),
            (350, 304, RED),
            (650, 609, GREEN),
            (950, 913, GREEN),
            (1250, 1217, BLUE),
            (1550, 1523, BLUE),
            (1850, 1826, YELLOW),
            (2150, 2129, YELLOW),
        ],
    },
    // Several decode threads.
    Recorded {
        name: "mp4-av1-1920x1080.mp4",
        size: (1920, 1080),
        frames: [
            (50, 0, RED),
            (350, 305, RED),
            (650, 610, GREEN),
            (950, 914, GREEN),
            (1250, 1219, BLUE),
            (1550, 1524, BLUE),
            (1850, 1828, YELLOW),
            (2150, 2131, YELLOW),
        ],
    },
];

#[test]
fn av1_frames_have_chromes_times_and_colors() {
    frames_are_chromes(&FILES, &Codec::Av1, [3, 3, 3]);
}

/// The edit list of the file starts 700 ms into its media: the frames before
/// it are decoded and not shown. In Chrome too the first frame is green and
/// the video 1.664 s long.
#[test]
fn frames_before_the_edit_list_are_not_shown() {
    let mut file = open("mp4-av1-edit-list.mp4").expect("the file opens");
    let frame = file.next_video_frame().expect("decodes").expect("a frame");
    assert_eq!(rgb(&frame.image, 240, 60), Some(GREEN));
}

/// A caller may send all packets before it asks for a picture: the frames that
/// the threads still decode are not lost at the end.
#[test]
fn the_drain_gives_the_frames_of_all_threads() {
    assert_eq!(times_when_full("mp4-av1-1920x1080.mp4").len(), 24);
}

#[test]
fn damaged_av1_ends() {
    damaged_copies_end(&FILES.map(|f| f.name), 150);
}
