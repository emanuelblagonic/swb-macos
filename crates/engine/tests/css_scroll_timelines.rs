//! Scroll-driven animations (Scroll-driven Animations 1, ADR 0210) against Chrome 159: the
//! progress on scroll and view timelines, keyframes with the names of ranges, the frames in which
//! a value changes, the events, what scripts see and change, and the texts of the properties.

#![allow(clippy::unwrap_used)] // Test code.

mod common;

use common::script_lines::compare;

/// 108 animations at up to eight scroll offsets, and the timing that scripts see.
#[test]
fn progress_follows_the_offset() {
    compare(
        include_str!("data/scroll-timeline-progress.html"),
        include_str!("data/scroll-timeline-progress.js"),
        include_str!("data/scroll-timeline-progress.txt"),
        &[
            // swb has no negative scroll offsets in right-to-left boxes.
            (
                "rtl x",
                "0 30 50 80 100 150 | running, now 75, start 0, duration auto 100, delay 0, end \
                 100, active 100, progress 0.75",
                "0 0 0 0 0 0 | running, now 0, start 0, duration auto 100, delay 0, end 100, \
                 active 100, progress 0",
            ),
            // Chrome measures an inline subject from the top of its block, not of its line.
            (
                "inline subject",
                "0 17.094 85.4701 188.034",
                "0 15.3846 83.7607 186.325",
            ),
        ],
    );
}

/// Keyframes such as `entry 100% { … }`: their places, the order at equal offsets, and the
/// missing keyframes at 0% and 100%.
#[test]
fn keyframes_stand_at_the_ranges() {
    compare(
        include_str!("data/scroll-timeline-keyframes.html"),
        include_str!("data/scroll-timeline-keyframes.js"),
        include_str!("data/scroll-timeline-keyframes.txt"),
        &[],
    );
}

/// The frame in which a value changes, the events, and changes of `animation-timeline`.
#[test]
fn values_change_with_the_frames() {
    compare(
        include_str!("data/scroll-timeline-frames.html"),
        include_str!("data/scroll-timeline-frames.js"),
        include_str!("data/scroll-timeline-frames.txt"),
        &[
            // A new animation has its value one frame earlier.
            ("3", "50px running,true,null", "100px running,false,50"),
            // A new range of a paused animation shows at once; in Chrome it waits for the next
            // change of the play state.
            ("45", "0px", "100px"),
            ("46", "0px", "100px"),
        ],
    );
}

/// `pause()`, `play()`, `finish()`, `reverse()`, times that scripts set, and names that come and
/// go in a `timeline-scope`.
#[test]
fn scripts_and_names_change_the_animation() {
    compare(
        include_str!("data/scroll-timeline-scripts.html"),
        include_str!("data/scroll-timeline-scripts.js"),
        include_str!("data/scroll-timeline-scripts.txt"),
        &[],
    );
}

/// A new timing, a new effect and new keyframes from a script: the times stay percentages. Then
/// names in long lists.
#[test]
fn the_effect_changes_on_the_timeline() {
    compare(
        include_str!("data/scroll-timeline-changes.html"),
        include_str!("data/scroll-timeline-changes.js"),
        include_str!("data/scroll-timeline-changes.txt"),
        &[
            // Chrome shows the value of the new timing only after the next scroll.
            (
                "css change after",
                "now 0, d 50000 20000 1 both, c 71.43 100 0.3 0, t 50 0 running ; later 0,",
                "now 60, d 50000 20000 1 both, c 71.43 100 0.3 0, t 50 0 running ; later 60,",
            ),
            // Until the next frame Chrome has the new range without a start time.
            (
                "range change after a new effect",
                "now 200, d 100000 0 1 both, c 100 100 0.5 0, t 50 null finished",
                "now 100, d 100000 0 1 both, c 100 100 0.5 0, t 50 0 finished",
            ),
        ],
    );
}

/// The specified and computed texts of the properties, and of the keyframe selectors.
#[test]
fn texts_are_those_of_chrome() {
    compare(
        include_str!("data/scroll-timeline-texts.html"),
        include_str!("data/scroll-timeline-texts.js"),
        include_str!("data/scroll-timeline-texts.txt"),
        &[],
    );
}
