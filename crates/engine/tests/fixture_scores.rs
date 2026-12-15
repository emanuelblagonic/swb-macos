//! Ratchet test: the geometry score of every page fixture must not drop
//! below the value stored in `fixtures/scores.json` (written by
//! `just update-scores`). See docs/testing.md and ADR 0005.

mod common;

use std::sync::Arc;

use swb_engine::{Size, Url};
use swb_net::ReplayFetcher;

const TOLERANCE: f32 = 2.0;
/// The Python tool and this test align differing tag sequences with
/// different diff implementations; allow for small differences.
const SLACK: f64 = 0.002;

#[test]
fn fixture_geometry_scores_do_not_regress() {
    let root = common::repo_root();
    let text = std::fs::read_to_string(root.join("fixtures/scores.json"))
        .expect("fixtures/scores.json must exist (write it with `just update-scores`)");
    let scores: serde_json::Value = serde_json::from_str(&text).expect("valid scores.json");
    let mut failures = Vec::new();
    for (name, stored) in scores.as_object().expect("an object") {
        let dir = root.join("fixtures/pages").join(name);
        let meta: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("fixture.json")).expect("fixture.json"),
        )
        .expect("valid fixture.json");
        let url = Url::parse(meta["url"].as_str().expect("url")).expect("valid URL");
        let fetcher = Arc::new(ReplayFetcher::load(&dir).expect("fixture loads"));
        let actual = common::load_boxes(fetcher, url, Size::new(1280.0, 800.0));
        let reference = common::read_dump(&dir.join("reference/boxes.json"));
        let result = common::compare(&reference, &actual, TOLERANCE);
        let minimum = stored["geometry"].as_f64().unwrap_or(0.0);
        eprintln!(
            "{name}: geometry {:.4} (stored {minimum:.4})",
            result.geometry
        );
        if result.geometry + SLACK < minimum {
            failures.push(format!(
                "{name}: geometry {:.4} < stored {minimum:.4}\n    {}",
                result.geometry,
                result.mismatches.join("\n    ")
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "fixture scores regressed:\n{}",
        failures.join("\n")
    );
}

/// M18 works item 7: the racing game's page with JavaScript off (the black canvas) renders as
/// Chromium's screenshot of the fixture, pixel by pixel (the tool's score is 1.0000; the
/// channels may differ by 2 at most).
#[test]
fn the_racing_game_without_javascript_is_chromiums_screenshot() {
    let mut page = common::load_fixture(
        "super-on-and-off-road",
        false,
        Size::new(1280.0, 800.0),
        |_| {},
    )
    .expect("the committed fixture of the racing game");
    common::settle(&mut page);
    let got = common::render_viewport(&mut page);
    let want = swb_engine::Pixmap::decode_png(
        &std::fs::read(
            common::repo_root()
                .join("fixtures/pages/super-on-and-off-road/reference/screenshot.png"),
        )
        .expect("the reference screenshot"),
    )
    .expect("a valid PNG");
    assert_eq!((got.width(), got.height()), (want.width(), want.height()));
    let mut different = 0;
    for y in 0..got.height() {
        for x in 0..got.width() {
            let (a, b) = (common::rgb(&got, x, y), common::rgb(&want, x, y));
            if a.0.abs_diff(b.0) > 2 || a.1.abs_diff(b.1) > 2 || a.2.abs_diff(b.2) > 2 {
                different += 1;
            }
        }
    }
    assert_eq!(
        different, 0,
        "pixels that differ from Chromium's by more than 2"
    );
}

/// M20 works item 5: the `YouTube` watch page with JavaScript off (the committed fixture
/// `fixtures/pages/youtube-watch`) renders as Chromium's screenshot: the share of pixels that
/// differ by more than 32 in a channel (the tool's threshold) stays under 0.5 %, the score of
/// 0.995 that the works list asks for (the tool's value is 0.9951).
#[test]
fn the_youtube_watch_page_without_javascript_is_close_to_chromiums_screenshot() {
    let mut page = common::load_fixture("youtube-watch", false, Size::new(1280.0, 800.0), |_| {})
        .expect("the committed fixture of the YouTube watch page");
    common::settle(&mut page);
    let got = common::render_viewport(&mut page);
    let want = swb_engine::Pixmap::decode_png(
        &std::fs::read(
            common::repo_root().join("fixtures/pages/youtube-watch/reference/screenshot.png"),
        )
        .expect("the reference screenshot"),
    )
    .expect("a valid PNG");
    assert_eq!((got.width(), got.height()), (want.width(), want.height()));
    let mut different = 0_usize;
    for y in 0..got.height() {
        for x in 0..got.width() {
            let (a, b) = (common::rgb(&got, x, y), common::rgb(&want, x, y));
            let d =
                a.0.abs_diff(b.0)
                    .max(a.1.abs_diff(b.1))
                    .max(a.2.abs_diff(b.2));
            different += usize::from(d > 32);
        }
    }
    // 0.5 % of the pixels: 5,120 of 1,024,000 (the page has 5,045).
    let most = (got.width() * got.height()) as usize / 200;
    eprintln!("youtube-watch without JavaScript: {different} pixels over 32 (at most {most})");
    assert!(
        different <= most,
        "{different} pixels differ from Chromium's by more than 32 (at most {most}: the score 0.995)"
    );
}

/// M19 works item 1: the strategy game's page with JavaScript off renders as Chromium's
/// screenshot of the fixture. The tool's pixel score (a pixel differs when a channel differs by
/// more than 32) is 0.9997; the rest is glyph edges, the dither of gradients and the blur of the
/// card's shadow, so the test bounds the count of such pixels (`MEASURED_DIFFERENT`: 344 of
/// 1,024,000, the largest difference 102).
#[test]
fn the_strategy_game_without_javascript_is_close_to_chromiums_screenshot() {
    /// Pixels that differ by more than 32 in a channel (the tool's threshold): measured.
    const MEASURED_DIFFERENT: usize = 344;
    /// The largest difference in a channel: measured.
    const MEASURED_LARGEST: u8 = 102;
    let mut page = common::load_fixture("senko-rts", false, Size::new(1280.0, 800.0), |_| {})
        .expect("the committed fixture of the strategy game");
    common::settle(&mut page);
    let got = common::render_viewport(&mut page);
    let want = swb_engine::Pixmap::decode_png(
        &std::fs::read(
            common::repo_root().join("fixtures/pages/senko-rts/reference/screenshot.png"),
        )
        .expect("the reference screenshot"),
    )
    .expect("a valid PNG");
    assert_eq!((got.width(), got.height()), (want.width(), want.height()));
    let (mut different, mut largest) = (0, 0);
    for y in 0..got.height() {
        for x in 0..got.width() {
            let (a, b) = (common::rgb(&got, x, y), common::rgb(&want, x, y));
            let d =
                a.0.abs_diff(b.0)
                    .max(a.1.abs_diff(b.1))
                    .max(a.2.abs_diff(b.2));
            largest = largest.max(d);
            different += usize::from(d > 32);
        }
    }
    eprintln!("senko-rts without JavaScript: {different} pixels over 32, largest {largest}");
    assert!(
        different <= MEASURED_DIFFERENT,
        "{different} pixels differ from Chromium's by more than 32 (measured {MEASURED_DIFFERENT})"
    );
    assert!(
        largest <= MEASURED_LARGEST,
        "a pixel differs from Chromium's by {largest} (measured {MEASURED_LARGEST})"
    );
}
