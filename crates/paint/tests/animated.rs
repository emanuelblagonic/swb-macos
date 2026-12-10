//! Animated GIF, WebP and APNG files against what Chromium showed (ADR 0056).
//!
//! `tests/data/animated/` holds the files (`tools/make_animated_cases.py`);
//! `tests/data/animated-chromium.json` holds what Chromium 148 drew for each: the colors of a
//! window of 4 x 2 or 8 x 8 px at the top left of a gray page (`#808080`), as the distinct
//! states and the series of (ms, state) of the first changes that a screenshot loop saw (the
//! `watch` query of `swbtools probe`; 20 to 40 ms resolution, and the start of the animation
//! lies a few ms before the first screenshot). A test takes swb's frame in the middle of each
//! frame that lasts 200 ms or more and compares it with the state that Chromium showed then.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use serde_json::Value;
use swb_paint::{Animation, decode};

const GRAY: u8 = 0x80;

/// Files whose frames differ from Chromium's, with the reason (ADR 0056 section 7).
const DEPARTURES: &[(&str, &str)] = &[
    (
        "apng-dispose-2",
        "dispose `previous` after a frame that disposed to the background: the decoder of the \
         `image` crate restores the canvas from before that disposal",
    ),
    (
        "gif-disposal-4",
        "disposal method 4 restores the previous canvas in Chromium; the decoder keeps the frame",
    ),
    (
        "gif-larger-frame",
        "a first frame larger than the screen: Chromium sizes the image to it, the decoder fails",
    ),
    (
        "gif-larger-later",
        "a later frame larger than the screen: Chromium clips it, the decoder fails",
    ),
    (
        "gif-outside-first",
        "a first frame that reaches beyond the screen: Chromium widens the image (6 x 2)",
    ),
    (
        "gif-outside-partly",
        "a later frame that reaches beyond the screen: Chromium clips it, the decoder fails",
    ),
    (
        "gif-screen-zero",
        "a screen of 0 x 0: Chromium takes the size of the frame",
    ),
    (
        "gif-truncated-inside-3",
        "a frame cut short: Chromium shows the rows that decoded, swb does not play it",
    ),
];

/// A window of pixels as hex RGB, 3 bytes each.
type State = Vec<[u8; 3]>;

fn data_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data")
}

fn file_name(case: &str) -> String {
    let extension = if case.starts_with("gif-") {
        "gif"
    } else if case.starts_with("apng-") {
        "png"
    } else {
        "webp"
    };
    format!("{case}.{extension}")
}

fn parse_state(hex: &str) -> State {
    (0..hex.len() / 6)
        .map(|i| {
            let byte = |j: usize| u8::from_str_radix(&hex[i * 6 + j * 2..i * 6 + j * 2 + 2], 16);
            [byte(0).unwrap(), byte(1).unwrap(), byte(2).unwrap()]
        })
        .collect()
}

/// The window of a frame composited over the gray page: `size` is the window (4 x 2 or 8 x 8).
fn window(pixmap: &swb_paint::Pixmap, pixels: usize) -> State {
    let (w, h) = if pixels == 8 { (4, 2) } else { (8, 8) };
    let mut out = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let px = if x < pixmap.width() && y < pixmap.height() {
                pixmap.pixel(x, y)
            } else {
                None
            };
            out.push(match px {
                // Premultiplied: color + (1 - alpha) * gray.
                Some(p) => {
                    let rest = 255 - u32::from(p.alpha());
                    let over = |c: u8| (u32::from(c) + (rest * u32::from(GRAY) + 127) / 255) as u8;
                    [over(p.red()), over(p.green()), over(p.blue())]
                }
                None => [GRAY; 3],
            });
        }
    }
    out
}

fn close(a: &State, b: &State) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(p, q)| p.iter().zip(q).all(|(x, y)| x.abs_diff(*y) <= 3))
}

fn show(state: &State) -> String {
    state
        .iter()
        .map(|p| format!("{:02x}{:02x}{:02x}", p[0], p[1], p[2]))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn frames_match_chromium_at_the_middle_of_each_frame() {
    let answers: Value = serde_json::from_slice(
        &std::fs::read(data_dir().join("animated-chromium.json")).expect("the answers file"),
    )
    .expect("valid JSON");
    let cases = answers["cases"].as_object().expect("cases");
    let mut checked = 0;
    let mut failures = Vec::new();
    for (case, entry) in cases {
        if DEPARTURES.iter().any(|(name, _)| name == case) {
            continue;
        }
        let states: Vec<State> = entry["states"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| parse_state(s.as_str().unwrap()))
            .collect();
        let series: Vec<(i64, usize)> = entry["series"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| (e[0].as_i64().unwrap(), e[1].as_u64().unwrap() as usize))
            .collect();
        let Some(first) = states.first() else {
            continue;
        };
        let pixels = first.len();
        let data = std::fs::read(data_dir().join("animated").join(file_name(case))).unwrap();
        let Some(mut animation) = Animation::probe(&data) else {
            // Not animated: the first state is what the image shows.
            if states.len() == 1
                && let Ok(image) = decode(&data)
                && let Some(pixmap) = image.raster()
                && !close(&window(pixmap, pixels), first)
            {
                failures.push(format!(
                    "{case}: still image {} (Chromium {})",
                    show(&window(pixmap, pixels)),
                    show(first)
                ));
            }
            continue;
        };
        let t0 = series[0].0;
        let timing = animation.timing().clone();
        let mut start = 0u64;
        for index in 0..timing.frames() * 2 {
            let frame = index % timing.frames();
            let delay = (timing.at(start).next_change.unwrap_or(start + 1) - start).max(1);
            let at = start + delay / 2;
            start += delay;
            if delay < 200 {
                continue;
            }
            let chromium_time = t0 + at as i64;
            let Some(last) = series.last() else { break };
            if chromium_time > last.0 - 40 {
                break;
            }
            let expected = series
                .iter()
                .rev()
                .find(|(t, _)| *t <= chromium_time)
                .map(|(_, s)| &states[*s])
                .unwrap();
            let position = timing.at(at);
            assert_eq!(position.index, frame, "{case}: frame at {at} ms");
            let mut budget = u64::MAX;
            let Some((reached, pixmap)) = animation.frame(position.index, &mut budget) else {
                failures.push(format!("{case}: frame {frame} did not decode"));
                break;
            };
            if reached != position.index {
                failures.push(format!("{case}: frame {frame} stopped at {reached}"));
                break;
            }
            let got = window(&pixmap, pixels);
            checked += 1;
            if !close(&got, expected) {
                failures.push(format!(
                    "{case}: frame {frame} at {at} ms: swb {} Chromium {}",
                    show(&got),
                    show(expected)
                ));
            }
        }
    }
    assert!(checked > 100, "{checked} frames checked");
    assert!(
        failures.is_empty(),
        "{} of {checked}:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Measurement, not a test: the time that the frames of the file in `SWB_ANIMATION_FILE`
/// take to decode in order (`cargo test -p swb-paint --test animated --release
/// time_the_frames -- --ignored --nocapture`). ADR 0056 section 8 has numbers.
#[test]
#[ignore = "a measurement"]
fn time_the_frames() {
    let Ok(path) = std::env::var("SWB_ANIMATION_FILE") else {
        return;
    };
    let data = std::fs::read(path).unwrap();
    let mut animation = Animation::probe(&data).expect("an animation");
    let frames = animation.timing().frames().min(40);
    let started = std::time::Instant::now();
    let mut budget = u64::MAX;
    for index in 0..frames {
        animation.frame(index, &mut budget).unwrap();
    }
    let each = started.elapsed() / frames as u32;
    eprintln!(
        "{:?} canvas, {frames} frames: {each:?} each, {} bytes of memory",
        animation.size(),
        animation.memory()
    );
}

/// The 25 points (x, y) that the probe case `youtube-preview` watched.
fn youtube_points() -> Vec<(u32, u32)> {
    [10, 50, 90, 130, 170]
        .iter()
        .flat_map(|&y| [10, 80, 160, 240, 310].map(|x| (x, y)))
        .collect()
}

/// The hover preview of the watch page (target 14): an animated WebP of 18 lossy frames with
/// alpha and blending, 320 x 180, 125 ms each. The file is in the fixture `youtube-watch`
/// (never committed: `SWB_YOUTUBE_FIXTURE` or the fixture of the main checkout; the test ends
/// without it). Chromium's colors at 25 points of each frame are in
/// `animated-youtube-chromium.json`.
#[test]
fn the_youtube_preview_matches_chromium() {
    let name = "files/af859e5ff2241154.webp";
    let candidates = [
        std::env::var("SWB_YOUTUBE_FIXTURE").ok().map(PathBuf::from),
        Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/js/youtube-watch")),
    ];
    let Some(data) = candidates
        .into_iter()
        .flatten()
        .find_map(|dir| std::fs::read(dir.join(name)).ok())
    else {
        eprintln!("the fixture youtube-watch is not here: skipped");
        return;
    };
    let answers: Value = serde_json::from_slice(
        &std::fs::read(data_dir().join("animated-youtube-chromium.json")).unwrap(),
    )
    .unwrap();
    let entry = &answers["cases"]["youtube-preview"];
    let states: Vec<State> = entry["states"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| parse_state(s.as_str().unwrap()))
        .collect();
    let series: Vec<usize> = entry["series"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e[1].as_u64().unwrap() as usize)
        .collect();

    let mut animation = Animation::probe(&data).expect("an animation");
    assert_eq!(animation.size(), (320, 180));
    let timing = animation.timing().clone();
    assert_eq!(timing.frames(), 18);
    assert_eq!(timing.play_ms(), 18 * 125);
    assert_eq!(timing.at(18 * 125 * 1000 + 130).index, 1);
    assert!(timing.at(u64::MAX).next_change.is_some());
    let points = youtube_points();
    let mut worst = 0u8;
    // Chromium showed the frames in order, each in a different state at these points.
    for (index, state) in series.iter().take(18).enumerate() {
        let mut budget = u64::MAX;
        let (reached, pixmap) = animation.frame(index, &mut budget).unwrap();
        assert_eq!(reached, index);
        for (n, &(x, y)) in points.iter().enumerate() {
            let p = pixmap.pixel(x, y).unwrap();
            let rest = 255 - u32::from(p.alpha());
            let over = |c: u8| (u32::from(c) + (rest * u32::from(GRAY) + 127) / 255) as u8;
            let got = [over(p.red()), over(p.green()), over(p.blue())];
            let want = states[*state][n];
            for channel in 0..3 {
                worst = worst.max(got[channel].abs_diff(want[channel]));
            }
        }
    }
    // The decoders and the blending round differently: 1 level measured.
    assert!(worst <= 3, "the largest difference is {worst} levels");
    // The frames again from the start, and a frame in the middle.
    let mut budget = u64::MAX;
    assert_eq!(animation.frame(17, &mut budget).unwrap().0, 17);
    assert_eq!(animation.frame(3, &mut budget).unwrap().0, 3);
}
