//! The oracle of the scroll shift (ADR 0044 section 23): after a scroll of
//! the viewport, `Page::render_update` moves the kept pixels and rasterizes
//! only the exposed strip, what does not move with the page and what the
//! edges of the viewport cut. Each frame is compared with a full render
//! (`common::damage::DamageOracle`, with its tolerance for rounding). The
//! sessions: synthetic pages with boxes that do not move with the page or
//! whose drawing depends on the viewport, at several scales, with scrolls in
//! both directions by small and large steps from the wheel, the keyboard and
//! scripts, and with changes of the document in the same frame; and scrolls
//! of the committed page fixtures.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use swb_engine::{ClockMode, JsonForm, Key, Modifiers, Page, PageClock, Pixmap, Point, Size, Url};

mod common;
use common::damage::DamageOracle;
use common::{CASE_PAGE, OnePage, load_fixture, new_page_at_scale, on_page_threads};

const VIEW: Size = Size::new(800.0, 600.0);

fn open(html: &str, scale: f32) -> Page {
    let mut page = new_page_at_scale(Arc::new(OnePage::with_data_urls(html)), 2, VIEW, scale);
    page.set_javascript(true);
    page.set_animations(true);
    page.set_clock(PageClock::new(ClockMode::Virtual, None));
    page.set_paints_frames(true);
    page.set_scroll_indicators(true);
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    page
}

/// The data URL of a PNG of 19 x 14 px with a pattern.
fn picture() -> String {
    let mut pixmap = Pixmap::new(19, 14).unwrap();
    for (i, pixel) in pixmap.data_mut().chunks_mut(4).enumerate() {
        let (x, y) = ((i % 19) as u8, (i / 19) as u8);
        pixel.copy_from_slice(&[x * 13, y * 18, (x ^ y) * 8, 255]);
    }
    let bytes = pixmap.encode_png().unwrap();
    let mut url = "data:image/png,".to_owned();
    for b in bytes {
        write!(url, "%{b:02x}").unwrap();
    }
    url
}

/// The boxes of a page section; every section has them at another place
/// relative to the device pixels.
fn section(i: usize, png: &str) -> String {
    format!(
        "<section style='padding-top:{}px'><h2>Section {i}</h2>\
         <p>Text of the section with <b>bold</b>, <i>italic</i> and <a href=#>a link</a>, long \
         enough for a second line in a narrow column of the page. &#128512; {i}</p>\
         <div class='b round'>rounded</div><div class='b dash'>dashed</div>\
         <div class='b mixed'>mixed</div><div class='b shadow'>shadow</div>\
         <div class='b rot'>rotated</div><div class='b big'>scaled</div>\
         <div class='b lin'></div><div class='b hard'></div><div class='b rep'></div>\
         <div class='b rad'></div><div class='b tile'></div>\
         <div class='b mask'>masked</div><div class='b clip'>clipped</div>\
         <div class='b poly'>polygon</div><div class='b blur'>blurred</div>\
         <div class='b glass'>glass</div><div class='b fade'><div class='b round'>faded</div></div>\
         <div class='b diff'></div><div class='b box'><p>in a scroll container</p><p>two</p>\
         <p>three</p><p>four</p></div>\
         <img class='b' src='{png}' width=83 height=61>\
         <svg class='b' viewBox='0 0 30 20'><path d='M2 18 Q15 -10 28 18' fill=none stroke=teal \
         stroke-width=3 /><circle cx=15 cy=12 r=5 fill=orange /></svg></section>",
        (i * 7) % 13
    )
}

const STYLE: &str = "html{width:940px}body{margin:0 20px;font:15.3px/1.37 sans-serif;width:900px;\
background:linear-gradient(#fff,#dfe8f4)}\
h2{position:sticky;top:46px;background:#fffc;margin:0;border-bottom:1px solid #888}\
header{position:fixed;left:0;top:0;width:100%;height:46px;background:#fffa;\
backdrop-filter:blur(6px);border-bottom:1px solid #ccc;z-index:9}\
aside{position:fixed;right:9px;bottom:7px;width:90px;height:60px;border-radius:14px;\
background:#246;color:#fff;opacity:.8;z-index:8}\
.b{display:inline-block;width:97px;height:63.4px;margin:5.3px;box-sizing:border-box;\
vertical-align:top;overflow:hidden}\
.round{border:2.5px solid #b22;border-radius:17px;background:#fee}\
.dash{border:3px dashed #06c;border-radius:9px}\
.mixed{border-style:solid dotted double groove;border-width:9px 6px 8px 11px;\
border-color:#c00 #0a0 #00c #a0a}\
.shadow{box-shadow:4px 7px 11px #0008;border-radius:8px;background:#ffd}\
.rot{transform:rotate(11deg);background:#cfc;border:1px solid #080}\
.big{transform:scale(1.4,.8);background:#ccf;border-radius:12px}\
.lin{background:linear-gradient(30deg,#f80,#08f 60%,#0f0)}\
.hard{background:linear-gradient(#c33 33%,#3c3 33% 66%,#33c 66%)}\
.rep{background:repeating-linear-gradient(45deg,#222 0 5px,#eee 5px 11px)}\
.rad{background:radial-gradient(circle at 30% 60%,#fff,#306 80%);border-radius:50%}\
.tile{background:radial-gradient(#d22 30%,transparent 32%) 0 0/13px 11px}\
.mask{background:#808;color:#fff;-webkit-mask-image:linear-gradient(90deg,#000,transparent);\
mask-image:linear-gradient(90deg,#000,transparent)}\
.clip{background:#088;clip-path:circle(41%)}\
.poly{background:#880;clip-path:polygon(50% 0,100% 100%,0 80%)}\
.blur{background:#f0c;filter:blur(3px)}\
.glass{backdrop-filter:blur(4px) invert(1);background:#fff4;margin-left:-40px}\
.fade{opacity:.6;background:#9cf}\
.diff{background:#fa0;mix-blend-mode:difference;margin-left:-30px;border-radius:20px}\
.box{overflow:auto;border:1px solid #000}";

/// The page of the synthetic sessions; `more` goes into its style sheet.
fn boxes(more: &str) -> String {
    let png = picture();
    let sections: String = (0..12).map(|i| section(i, &png)).collect();
    format!(
        "<!DOCTYPE html><style>{STYLE}{more}</style><header>A fixed header</header>\
         <aside>fixed</aside>{sections}"
    )
}

/// How many of the scrolls must have moved the kept pixels.
fn check_moved(label: &str, oracle: &DamageOracle, at_least: usize) {
    assert!(
        oracle.scrolled_frames >= at_least,
        "{label}: at least {at_least} frames move their pixels: {}",
        oracle.summary()
    );
}

/// Script scrolls of the page `html` at `scale`; every offset is a multiple
/// of 4, so the pixels move at each of the scales. Every third step changes
/// the document before the frame.
fn script_scrolls(name: &str, html: &str, scale: f32, moves: usize) -> String {
    let mut page = open(html, scale);
    let mut oracle = DamageOracle::default();
    let label = format!("{name} (scale {scale})");
    oracle.step(&mut page, &format!("{label}: first"));
    let steps = [
        (0, 4),
        (0, 56),
        (0, 180),
        (0, 640),
        (0, 600),
        (0, 1000),
        (24, 1000),
        (100, 1040),
        (96, 1040),
        (0, 980),
        (0, 400),
        (0, 396),
        (0, 0),
        (0, 2400),
        (0, 2500),
        (0, 2300),
        (0, 100_000),
        (0, 1920),
        (0, 1860),
        (0, 1840),
    ];
    for (i, (x, y)) in steps.into_iter().enumerate() {
        let change = match i % 6 {
            2 => {
                "for (const p of document.querySelectorAll('.round')) \
                  p.style.background = p.style.background ? '' : '#aef';"
            }
            5 => {
                "for (const p of document.querySelectorAll('h2')) \
                  p.textContent += ' changed';"
            }
            _ => "",
        };
        let script = format!("{change} scrollTo({x}, {y}); scrollY");
        page.evaluate(&script, JsonForm::Strict).unwrap();
        oracle.step(&mut page, &format!("{label}: step {i} to ({x}, {y})"));
    }
    check_moved(&label, &oracle, moves);
    format!("{label}: {}", oracle.summary())
}

/// Runs sessions of a name, a page, a scale and the least number of scrolls
/// that move the kept pixels.
fn run_all(sessions: Vec<(&'static str, String, f32, usize)>) {
    let runs = sessions
        .into_iter()
        .map(|(name, html, scale, moves)| move || script_scrolls(name, &html, scale, moves));
    let runs: Vec<_> = runs.collect();
    for summary in on_page_threads(runs) {
        eprintln!("{summary}");
    }
}

#[test]
fn script_scrolls_of_boxes() {
    run_all(vec![
        ("boxes", boxes(""), 1.0, 9),
        ("boxes", boxes(""), 1.25, 9),
        ("boxes", boxes(""), 1.5, 9),
        ("boxes", boxes(""), 2.0, 9),
    ]);
}

/// What moves with the page in one mode and not in the other: groups with
/// fixed and sticky boxes inside, a fixed root background, blend modes, a
/// frame, a table with collapsed borders, columns, negative and large
/// coordinates, a `backdrop-filter` over most of the viewport.
#[test]
fn script_scrolls_of_groups_with_fixed_content() {
    let fixed = "<!DOCTYPE html><style>html{width:960px}body{margin:0;height:3500px;font:14px sans-serif;\
        background:#fff linear-gradient(120deg,#fff,#fc8) fixed}\
        .g{position:relative;margin:30px;height:300px;border-radius:25px;border:4px solid #06c}\
        .f{position:fixed;width:120px;height:80px;border-radius:18px;background:#0a8}\
        .s{position:sticky;top:20px;background:#fd8;height:30px;border-radius:9px}\
        table{border-collapse:collapse}td{border:3px dotted #333;padding:7px}\
        iframe{width:300px;height:180px;border:2px solid red;border-radius:12px}\
        .c{columns:3;column-rule:2px dashed #909;height:120px}</style>\
        <div class=g style='opacity:.5'><div class=f style='left:300px;top:10px'>opacity</div>\
        <div class=s>sticky</div></div>\
        <div class=g style='filter:none;mix-blend-mode:multiply;background:#ffd'>\
        <div class=f style='left:500px;top:200px'>blend</div><div class=s>sticky</div></div>\
        <div class=g style='filter:blur(2px)'><div class=s>sticky in a filter</div></div>\
        <div class=g style='clip-path:inset(10px round 40px)'><div class=s>sticky in a clip</div>\
        </div><iframe srcdoc=\"<body style='height:600px;background:linear-gradient(#8f8,#88f)'>\
        <p>a frame</p><p style='position:sticky;top:0;background:#fff'>sticky</p>\"></iframe>\
        <table><tr><td>one<td>two<tr><td>three<td>four</table>\
        <div class=g style='transform:rotate(2deg) scale(1.02)'><div class=s>sticky</div>\
        <div class=f style='left:20px;top:90px'>fixed in a transform</div></div>\
        <div class='g c'>Text in columns with rules between them, over some lines. Text in \
        columns with rules between them, over some lines.</div>\
        <div class=g style='transform:rotate(-30deg);height:900px;background:#ddf'>tall</div>";
    let glass = boxes("header{height:400px;backdrop-filter:blur(3px)}");
    let zoomed = boxes("section{zoom:1.1}h2{top:0}header{mix-blend-mode:difference}");
    let still = boxes("header,aside{display:none}h2{position:static}");
    run_all(vec![
        ("fixed content", fixed.to_owned(), 1.0, 5),
        ("fixed content", fixed.to_owned(), 1.25, 5),
        ("fixed content", fixed.to_owned(), 2.0, 5),
        ("glass", glass, 1.0, 3),
        ("zoomed", zoomed.clone(), 1.0, 9),
        ("zoomed", zoomed, 2.0, 9),
        ("still", still.clone(), 1.25, 9),
        ("still", still, 2.0, 9),
    ]);
}

/// The wheel and the keys, with ticks of running animations between and in
/// the frames of the scrolls.
fn input_scrolls(scale: f32) -> String {
    let html = boxes(
        "@keyframes k{to{transform:rotate(200deg) scale(1.2)}}\
         .rot{animation:k 2s linear infinite}\
         @keyframes c{to{background:#0f0}}aside{animation:c 1s linear infinite}",
    );
    let mut page = open(&html, scale);
    let mut oracle = DamageOracle::default();
    let label = format!("input (scale {scale})");
    oracle.step(&mut page, &format!("{label}: first"));
    for (i, (dx, dy)) in [
        (0.0, 53.0),
        (0.0, 53.0),
        (0.0, 7.5),
        (13.0, 1.0),
        (0.0, -53.0),
        (-60.0, 0.0),
        (0.0, 700.0),
    ]
    .into_iter()
    .enumerate()
    {
        page.wheel(300.0, 300.0, dx, dy);
        oracle.step(&mut page, &format!("{label}: wheel {i}"));
        page.wheel(300.0, 300.0, dx, dy);
        page.run_event_loop(Duration::from_millis(33), Duration::from_secs(10));
        oracle.step(&mut page, &format!("{label}: wheel {i} and a tick"));
    }
    for key in [
        Key::PageDown,
        Key::ArrowDown,
        Key::ArrowDown,
        Key::ArrowUp,
        Key::PageUp,
        Key::End,
        Key::ArrowUp,
        Key::Home,
    ] {
        page.key_down(&key, Modifiers::NONE);
        page.key_up(&key, Modifiers::NONE);
        oracle.step(&mut page, &format!("{label}: {key:?}"));
    }
    check_moved(&label, &oracle, 8);
    format!("{label}: {}", oracle.summary())
}

#[test]
fn wheel_and_key_scrolls_with_animations() {
    for summary in on_page_threads([1.0, 2.0].map(|scale| move || input_scrolls(scale))) {
        eprintln!("{summary}");
    }
}

/// Scrolls of a page fixture as a wheel makes them, a page down, back up,
/// and with the pointer over the content.
fn fixture_scrolls(name: &str, scale: f32) -> Option<String> {
    let mut page = load_fixture(name, false, VIEW, |page| {
        page.set_viewport(VIEW, scale);
        page.set_scroll_indicators(true);
    })?;
    let mut oracle = DamageOracle::default();
    let label = format!("{name} (scale {scale})");
    oracle.step(&mut page, &format!("{label}: first"));
    let mut y = 0.0;
    for (i, dy) in [
        52.0, 52.0, 104.0, 540.0, 540.0, -52.0, -540.0, 1200.0, 52.0, 156.0, 300.0, -4.0, 2000.0,
        -100.0,
    ]
    .into_iter()
    .enumerate()
    {
        y += dy;
        page.scroll_to(Point::new(0.0, y));
        if i % 3 == 1 {
            page.mouse_move(200.0 + 30.0 * i as f32, 300.0);
        }
        oracle.step(&mut page, &format!("{label}: step {i} to {y}"));
        y = page.scroll_position().y;
    }
    // A fixed box covers the viewport of the Craigslist page.
    let moves = if name == "craigslist-posting" { 0 } else { 5 };
    check_moved(&label, &oracle, moves);
    Some(format!("{label}: {}", oracle.summary()))
}

#[test]
fn scrolls_of_page_fixtures() {
    for scale in [1.0, 1.25, 2.0] {
        let names = [
            "ars-technica",
            "bbc",
            "craigslist-posting",
            "github-swb",
            "hacker-news",
            "senko-net",
            "videojs",
            "wikipedia-web-browser",
        ];
        for summary in on_page_threads(names.map(|name| move || fixture_scrolls(name, scale))) {
            eprintln!("{}", summary.expect("the page fixture is here"));
        }
    }
}
