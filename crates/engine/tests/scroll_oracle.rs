//! The oracle of the scroll shift (ADR 0075): after a scroll of the
//! viewport, `Page::render_update` moves the kept pixels and rasterizes
//! only the exposed strip, what does not move with the page, what the edges
//! of the viewport cut and what the raster does not draw alike at the two
//! offsets. Each frame must equal a full render bit for bit
//! (`common::damage::DamageOracle`). The sessions: synthetic pages with
//! boxes that do not move with the page or whose drawing depends on the
//! viewport, at the scales 0.5 to 2 and with a page zoom, with scrolls in
//! both directions by small and large steps from the wheel, the keyboard
//! and scripts, and with changes of the document in the same frame; images
//! at scales that move and that do not (raster and SVG images, pixelated,
//! tiled with a fractional origin, a video poster), canvases, border images
//! and 3D transforms (a flipped card, a cube, a plane in a perspective that the
//! viewport cuts); changes of
//! the zoom, the viewport size and the scale between scrolls; and scrolls
//! of the committed page fixtures. Each session also counts the frames that
//! moved their pixels, so that a change cannot turn the move off unnoticed.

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
    open_zoomed(html, scale, 1.0)
}

/// [`open`] with the page zoom `zoom`.
fn open_zoomed(html: &str, scale: f32, zoom: f64) -> Page {
    let mut page = new_page_at_scale(Arc::new(OnePage::with_data_urls(html)), 2, VIEW, scale);
    page.set_javascript(true);
    page.set_animations(true);
    page.set_clock(PageClock::new(ClockMode::Virtual, None));
    page.set_paints_frames(true);
    page.set_scroll_indicators(true);
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    if zoom != 1.0 {
        page.set_zoom(zoom);
    }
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
background:#eef2f8}\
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
fn script_scrolls(name: &str, html: &str, (scale, zoom): (f32, f64), moves: usize) -> String {
    let mut page = open_zoomed(html, scale, zoom);
    let mut oracle = DamageOracle::default();
    oracle.sampled = match name {
        // More than 64 visible copies are one pattern, which blends the edges of two
        // copies (`raster/border_image.rs`): the tile of a layer shows more of them than
        // the viewport.
        "border images" => 250,
        // The text of a plane with a perspective.
        "3d transforms" => 60,
        _ => 0,
    };
    let label = format!("{name} (scale {scale}, zoom {zoom})");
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

/// Runs sessions of a name, a page, a scale and a zoom, and the least
/// number of scrolls that move the kept pixels.
fn run_all(sessions: Vec<(&'static str, String, (f32, f64), usize)>) {
    let runs = sessions
        .into_iter()
        .map(|(name, html, view, moves)| move || script_scrolls(name, &html, view, moves));
    let runs: Vec<_> = runs.collect();
    for summary in on_page_threads(runs) {
        eprintln!("{summary}");
    }
}

#[test]
fn script_scrolls_of_boxes() {
    // Every row of a section has boxes that a scroll draws anew (rotations,
    // masks, scaled images, clip paths): only the small scrolls move pixels.
    run_all(vec![
        ("boxes", boxes(""), (0.5, 1.0), 1),
        ("boxes", boxes(""), (0.75, 1.0), 2),
        ("boxes", boxes(""), (0.9, 1.0), 2),
        ("boxes", boxes(""), (1.0, 1.0), 2),
        ("boxes", boxes(""), (1.1, 1.0), 2),
        ("boxes", boxes(""), (1.25, 1.0), 2),
        ("boxes", boxes(""), (1.5, 1.0), 2),
        ("boxes", boxes(""), (2.0, 1.0), 2),
        ("boxes", boxes(""), (1.0, 1.1), 2),
    ]);
}

/// Scrolls of a page with boxes in several columns, with rules, shadows and
/// pieces of one box side by side (ADR 0079).
/// The scrolls of a multi-column scroll container are not here: a scroll
/// moves pixels only for the viewport (ADR 0075 section 1).
#[test]
fn script_scrolls_of_columns() {
    let columns = "<!DOCTYPE html><style>body{margin:0;font:14px sans-serif;width:960px}\
        .m{columns:3;column-gap:30px;column-rule:6px dashed #909;margin:20px;width:700px}\
        .round{border:5px double #06c;border-radius:20px;box-shadow:4px 6px 8px #0006,inset 0 0 0 5px #c80;\
        background:linear-gradient(#fc8,#8cf)}</style>"
        .to_owned()
        + "<div class=m><h2>Columns</h2><div class=round>"
        + &"<p>a line of the text in the box that goes on in the next column</p>".repeat(18)
        + "</div></div>";
    let html = format!(
        "{columns}{}",
        "<div class=m><p>more text</p></div>".repeat(60)
    );
    run_all(vec![
        ("columns", html.clone(), (1.0, 1.0), 2),
        ("columns", html.clone(), (1.25, 1.0), 2),
        ("columns", html, (1.0, 1.1), 2),
    ]);
}

/// What moves with the page in one mode and not in the other: groups with
/// fixed and sticky boxes inside, a fixed root background, blend modes, a
/// frame, a table with collapsed borders, columns, negative and large
/// coordinates, a `backdrop-filter` over most of the viewport.
#[test]
fn script_scrolls_of_groups_with_fixed_content() {
    let fixed = "<!DOCTYPE html><style>html{width:960px}body{margin:0;height:3500px;font:14px sans-serif;\
        background:#fff8ee}\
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
    // A background fixed to the viewport changes every pixel: each frame is
    // a full raster. A gradient over the page moves with it.
    let fixed_background =
        fixed.replace("#fff8ee}", "#fff linear-gradient(120deg,#fff,#fc8) fixed}");
    let gradient = boxes("body{background:linear-gradient(#fff,#dfe8f4)}");
    let glass = boxes("header{height:400px;backdrop-filter:blur(3px)}");
    let zoomed = boxes("section{zoom:1.1}h2{top:0}header{mix-blend-mode:difference}");
    let still = boxes("header,aside{display:none}h2{position:static}");
    // The glass header covers two thirds of the viewport and reads what is
    // under it: every frame is a full raster.
    run_all(vec![
        ("fixed content", fixed.to_owned(), (1.0, 1.0), 6),
        ("fixed content", fixed.to_owned(), (1.25, 1.0), 6),
        ("fixed content", fixed.to_owned(), (2.0, 1.0), 6),
        ("fixed background", fixed_background, (1.25, 1.0), 0),
        ("gradient", gradient, (1.0, 1.0), 5),
        ("glass", glass, (1.0, 1.0), 0),
        ("zoomed", zoomed.clone(), (1.0, 1.0), 3),
        ("zoomed", zoomed, (2.0, 1.0), 3),
        ("still", still.clone(), (1.1, 1.0), 4),
        ("still", still.clone(), (1.25, 1.0), 4),
        ("still", still, (2.0, 1.0), 4),
    ]);
}

/// The data URL of an SVG image of 19 x 14 px with curves.
fn vector_picture() -> &'static str {
    "data:image/svg+xml,<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"19\" height=\"14\" \
     viewBox=\"0 0 19 14\"><circle cx=\"9\" cy=\"7\" r=\"5.5\" fill=\"%23c40\"/><path \
     d=\"M0 14 Q9 -2 19 14\" fill=\"none\" stroke=\"%23048\" stroke-width=\"1.5\"/></svg>"
}

/// A page of images: the picture of 19 x 14 px at 1:1, 2x, 4x and 0.5x,
/// pixelated at 1:1 and 2x, an SVG image at 1:1 and 2x, tiled backgrounds
/// with a whole and a fractional origin, and a video's poster; every
/// section has them at another place relative to the device pixels.
fn images() -> String {
    let (png, svg) = (picture(), vector_picture());
    let section = |i: usize| {
        format!(
            "<section style='padding-top:{}.{}px'><h2>Images {i}</h2>\
             <img src='{png}' width=19 height=14><img src='{png}' width=38 height=28>\
             <img src='{png}' width=76 height=56><img src='{png}' style='width:9.5px;height:7px'>\
             <img class=px src='{png}' width=19 height=14>\
             <img class=px src='{png}' width=38 height=28>\
             <img src='{svg}' width=19 height=14><img src='{svg}' width=38 height=28>\
             <div class=tile></div><div class='tile frac'></div>\
             <video poster='{png}' style='width:38px;height:28px'></video></section>",
            (i * 7) % 13,
            (i * 3) % 10
        )
    };
    let sections: String = (0..16).map(section).collect();
    format!(
        "<!DOCTYPE html><style>body{{margin:0 10px;width:900px;font:14px sans-serif;\
         background:#f4f6f8}}h2{{margin:0;font-size:15px}}img,video,.tile{{margin:4px;\
         vertical-align:top}}.px{{image-rendering:pixelated}}\
         .tile{{display:inline-block;width:113px;height:71px;\
         background:url('{png}') 0 0/19px 14px}}.frac{{background-position:3.3px 1.7px}}\
         </style>{sections}"
    )
}

#[test]
fn script_scrolls_of_images() {
    // The images whose scale on the device is a power of two (1, 2, 4)
    // move with the pixels; the others are drawn anew. At the scales 1 and
    // 2 most images move: 9 of the 20 scrolls move their pixels, against 6
    // at the scales where most images are drawn anew (the rest of those
    // frames are full rasters).
    run_all(vec![
        ("images", images(), (0.5, 1.0), 6),
        ("images", images(), (1.0, 1.0), 9),
        ("images", images(), (1.1, 1.0), 6),
        ("images", images(), (1.5, 1.0), 6),
        ("images", images(), (2.0, 1.0), 9),
        ("images", images(), (1.0, 2.0), 9),
    ]);
}

/// A page of `image` elements of SVG, whose edges are soft: the picture at whole and at
/// fractional places, scaled, cut, stretched, rotated, in a pattern and in a mask.
fn svg_images() -> String {
    let (png, svg) = (picture(), vector_picture());
    let section = |i: usize| {
        format!(
            "<section style='padding-top:{}px'><h2>Images of SVG {i}</h2>\
             <svg width=440 height=40><image href='{png}' x=1 y=2 /><image href='{png}' \
             x=25.25 y=3.5 width=38 /><image href='{png}' x=70 width=30 height=30 \
             preserveAspectRatio='xMinYMax slice'/><image href='{svg}' x=110 width=38 \
             height=28 /><image href='{svg}' x=150 width=38 height=38 \
             preserveAspectRatio=none /><image href='{png}' x=200 y=-20 \
             transform='rotate(9)'/><pattern id=p{i} width=19 height=14 \
             patternUnits=userSpaceOnUse><image href='{png}'/></pattern><rect x=250 \
             width=60 height=30 fill='url(#p{i})'/><mask id=m{i}><image href='{svg}' \
             x=330 width=38 height=28 /></mask><rect x=330 width=60 height=30 \
             mask='url(#m{i})'/></svg></section>",
            (i * 7) % 13,
        )
    };
    let sections: String = (0..16).map(section).collect();
    format!(
        "<!DOCTYPE html><style>body{{margin:0 10px;width:900px;font:14px sans-serif}}\
         h2{{margin:0;font-size:15px}}</style>{sections}"
    )
}

#[test]
fn script_scrolls_of_svg_images() {
    run_all(vec![
        ("images of SVG", svg_images(), (1.0, 1.0), 6),
        ("images of SVG", svg_images(), (1.5, 1.0), 4),
        ("images of SVG", svg_images(), (2.0, 1.0), 6),
    ]);
}

/// A page of boxes with border images (M28 step 6): the picture of 19 x 14 px with every repeat
/// mode, a fill, an outset, fractional widths and slices, gradients as the source, a box that
/// is taller than the viewport (the edges of the viewport cut its parts and its copies) and one
/// that is wider than the page; every section has them at another place relative to the device
/// pixels.
fn border_images() -> String {
    let png = picture();
    let section = |i: usize| {
        format!(
            "<section style='padding-top:{}.{}px'><h2>Border images {i}</h2>\
             <div class='b stretch'></div><div class='b repeat'></div>\
             <div class='b round'></div><div class='b space'></div>\
             <div class='b fill'></div><div class='b odd'></div><div class='b lin'></div>\
             <div class='b rad'></div><div class='b con'></div>\
             <div class='tall'></div><div class='wide'></div></section>",
            (i * 7) % 13,
            (i * 3) % 10
        )
    };
    let sections: String = (0..10).map(section).collect();
    let image = format!("url('{png}')");
    format!(
        "<!DOCTYPE html><style>body{{margin:0 30px;width:900px;font:14px sans-serif;\
         background:#f4f6f8}}h2{{margin:0;font-size:15px}}\
         .b{{display:inline-block;width:113.4px;height:71.3px;margin:14px 9px;\
         box-sizing:border-box;border:11px solid #b60;vertical-align:top}}\
         .stretch{{border-image:{image} 5 / 11px stretch}}\
         .repeat{{border-image:{image} 5 4 / 11px repeat}}\
         .round{{border-image:{image} 5 / 11px round}}\
         .space{{border-image:{image} 5 / 11px space}}\
         .fill{{border-image:{image} 6 5 fill / 11px / 7px round space}}\
         .odd{{border-image:{image} 33.3% 21% / 7.3px 12.7px 9px 4.1px round}}\
         .lin{{border-image:linear-gradient(30deg,#f80,#08f 60%,#0f0) 12 / 11px round}}\
         .rad{{border-image:radial-gradient(circle at 30% 60%,#fff,#306 80%) 14 fill / 11px}}\
         .con{{border-image:conic-gradient(#d22,#2d2,#22d,#d22) 10 / 11px / 3px repeat}}\
         .tall{{height:1900px;width:60px;border:9px solid #b60;margin:20px 30px;\
         border-image:{image} 4 / 9px round}}\
         .wide{{height:70px;width:1500px;border:9px solid #b60;margin:20px 0;\
         border-image:{image} 5 / 9px repeat}}\
         </style>{sections}"
    )
}

#[test]
fn script_scrolls_of_border_images() {
    // A border image is damage when a scroll moves it: the scales of its parts and the starts
    // of its copies are fractions of a pixel. The rest of a frame (the text, the headers,
    // the boxes without one) moves with the pixels.
    run_all(vec![
        ("border images", border_images(), (0.5, 1.0), 1),
        ("border images", border_images(), (1.0, 1.0), 2),
        ("border images", border_images(), (1.25, 1.0), 2),
        ("border images", border_images(), (1.5, 1.0), 2),
        ("border images", border_images(), (2.0, 1.0), 2),
        ("border images", border_images(), (1.0, 1.1), 2),
    ]);
}

/// A page of 3D transforms (M28 step 7): a card flipped by `rotateY(180deg)` with
/// `backface-visibility: hidden`, a cube of six faces in a `preserve-3d` context with a
/// perspective, a plane turned in a perspective that is taller than the viewport (the edges of
/// the viewport cut it), and a box with `perspective()` in its transform; every section has
/// them at another place relative to the device pixels.
fn transforms_3d() -> String {
    let mut faces = String::new();
    for (t, c) in [
        ("translateZ(30px)", "#e33"),
        ("rotateY(180deg) translateZ(30px)", "#3e3"),
        ("rotateY(90deg) translateZ(30px)", "#33e"),
        ("rotateY(-90deg) translateZ(30px)", "#ee3"),
        ("rotateX(90deg) translateZ(30px)", "#e3e"),
        ("rotateX(-90deg) translateZ(30px)", "#3ee"),
    ] {
        write!(faces, "<i style='transform:{t};background:{c}'></i>").unwrap();
    }
    let section = |i: usize| {
        format!(
            "<section style='padding-top:{}.{}px'><h2>3D {i}</h2>\
             <div class=scene><div class=card><p class=front>front</p><p class=back>back</p>\
             </div></div>\
             <div class=scene><div class=cube>{faces}</div></div>\
             <div class=far><div class=plane>a plane in a perspective</div></div>\
             <div class=flat>perspective()</div></section>",
            (i * 7) % 13,
            (i * 3) % 10
        )
    };
    let sections: String = (0..10).map(section).collect();
    format!(
        "<!DOCTYPE html><style>body{{margin:0 30px;width:900px;font:14px sans-serif;\
         background:#f4f6f8}}h2{{margin:0;font-size:15px}}\
         .scene{{display:inline-block;width:90.3px;height:60.7px;margin:20px;\
         perspective:300px;vertical-align:top}}\
         .card{{position:relative;width:100%;height:100%;transform-style:preserve-3d;\
         transform:rotateY(180deg)}}\
         .card p{{position:absolute;inset:0;margin:0;backface-visibility:hidden}}\
         .front{{background:#c44}}.back{{background:#48c;transform:rotateY(180deg)}}\
         .cube{{position:relative;width:60px;height:60px;transform-style:preserve-3d;\
         transform:rotateX(-25deg) rotateY(35deg)}}\
         .cube i{{position:absolute;inset:0}}\
         .far{{display:inline-block;perspective:400px;width:200px;height:700px}}\
         .plane{{height:700px;background:linear-gradient(#fc8,#8cf);\
         transform:rotateX(15deg)}}\
         .flat{{display:inline-block;width:120px;height:70px;background:#9c6;\
         transform:perspective(150px) rotateY(30deg)}}\
         </style>{sections}"
    )
}

#[test]
fn script_scrolls_of_3d_transforms() {
    // A plane with a perspective is not a translation of the device pixels: it is damage when
    // a scroll moves it. The rest of a frame moves with the pixels (13 of the 20 scrolls at
    // each scale; the others are too far for a move). A plane whose top passes the eye would
    // have bounds without end and make every frame a full raster.
    run_all(vec![
        ("3d transforms", transforms_3d(), (1.0, 1.0), 10),
        ("3d transforms", transforms_3d(), (1.25, 1.0), 10),
        ("3d transforms", transforms_3d(), (2.0, 1.0), 10),
    ]);
}

/// A page of canvases that a script draws into (gradients, arcs, text).
fn canvases() -> String {
    let section = |i: usize| {
        format!(
            "<section style='padding-top:{}px'><h2>Canvas {i}</h2>\
             <canvas width=300 height=150></canvas><canvas width=150 height=75 \
             style='width:300px;height:150px'></canvas></section>",
            (i * 7) % 13
        )
    };
    let sections: String = (0..12).map(section).collect();
    format!(
        "<!DOCTYPE html><style>body{{margin:0 10px;width:900px;font:14px sans-serif}}\
         h2{{margin:0;font-size:15px}}canvas{{margin:3px;vertical-align:top}}</style>\
         {sections}<script>let n = 0;\
         for (const c of document.querySelectorAll('canvas')) {{\
           const g = c.getContext('2d'); n++;\
           const l = g.createLinearGradient(0, 0, c.width, c.height);\
           l.addColorStop(0, '#f80'); l.addColorStop(1, '#08f');\
           g.fillStyle = l; g.fillRect(0, 0, c.width, c.height);\
           g.beginPath(); g.arc(c.width / 3, c.height / 2, c.height / 3, 0, 5);\
           g.strokeStyle = '#123'; g.lineWidth = 3; g.stroke();\
           g.fillStyle = '#fff'; g.font = '16px sans-serif'; g.fillText('canvas ' + n, 8, 20);\
         }}</script>"
    )
}

#[test]
fn script_scrolls_of_canvases() {
    // A canvas at 1:1 on the device moves with the pixels.
    run_all(vec![
        ("canvases", canvases(), (0.9, 1.0), 9),
        ("canvases", canvases(), (1.0, 1.0), 11),
        ("canvases", canvases(), (1.25, 1.0), 9),
    ]);
}

/// What changes between two scrolls of [`view_changes`].
#[derive(Clone, Copy, Debug)]
enum Change {
    Scroll(f32),
    Zoom(f64),
    Resize(Size),
    Scale(f32),
}

/// Scrolls with changes of the page zoom, the viewport size and the scale
/// between them: the frame after a change is a full raster, the next
/// scrolls move the pixels again.
fn view_changes(name: &str, html: &str, (scale, other): (f32, f32), moves: usize) -> String {
    let mut page = open(html, scale);
    let mut oracle = DamageOracle::default();
    let label = format!("{name} (scale {scale}, then {other})");
    oracle.step(&mut page, &format!("{label}: first"));
    let changes = [
        Change::Scroll(400.0),
        Change::Scroll(452.0),
        Change::Zoom(1.2),
        Change::Scroll(600.0),
        Change::Scroll(652.0),
        Change::Scroll(604.0),
        Change::Zoom(0.9),
        Change::Scroll(300.0),
        Change::Scroll(352.0),
        Change::Resize(Size::new(700.0, 500.0)),
        Change::Scroll(500.0),
        Change::Scroll(552.0),
        Change::Scale(other),
        Change::Scroll(700.0),
        Change::Scroll(752.0),
        Change::Resize(VIEW),
        Change::Zoom(1.0),
        Change::Scroll(100.0),
        Change::Scroll(152.0),
        Change::Scroll(52.0),
    ];
    for (i, change) in changes.into_iter().enumerate() {
        match change {
            Change::Scroll(y) => page.scroll_to(Point::new(0.0, y)),
            Change::Zoom(zoom) => {
                page.set_zoom(zoom);
            }
            Change::Resize(size) => page.set_viewport(size, page.scale()),
            Change::Scale(scale) => page.set_viewport(page.viewport(), scale),
        }
        oracle.step(&mut page, &format!("{label}: step {i}, {change:?}"));
    }
    check_moved(&label, &oracle, moves);
    format!("{label}: {}", oracle.summary())
}

#[test]
fn scrolls_between_zoom_resize_and_scale_changes() {
    let still = boxes("header,aside{display:none}h2{position:static}");
    let runs = [
        ("images", images(), (1.0, 1.5)),
        ("images", images(), (1.25, 2.0)),
        ("still", still.clone(), (1.0, 1.5)),
        ("still", still, (1.25, 2.0)),
    ];
    let runs = runs.map(|(name, html, scales)| move || view_changes(name, &html, scales, 9));
    for summary in on_page_threads(runs) {
        eprintln!("{summary}");
    }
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
    // The turning boxes are layers: the lines of 1 px around them and their text are sampled
    // (up to 128 px).
    oracle.sampled = 100;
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
    // The bottom bands of rounded borders are drawn anew with their top
    // bands (M28 step 2, review fixes): 4 moves at the scale 1.25.
    check_moved(&label, &oracle, 4);
    format!("{label}: {}", oracle.summary())
}

#[test]
fn wheel_and_key_scrolls_with_animations() {
    for summary in on_page_threads([1.0, 1.25, 2.0].map(|scale| move || input_scrolls(scale))) {
        eprintln!("{summary}");
    }
}

/// A smooth scroll of a script, of the wheel and of a key (M28 step 8): each frame of the
/// animation is a whole device px offset, and each frame equals a full render. The page has a
/// scroll container (`.box`) that scrolls smoothly as well, in the same frames.
fn smooth_scrolls(scale: f32) -> String {
    let html = boxes(".box{height:90px}");
    let mut page = open(&html, scale);
    page.set_smooth_user_scroll(true);
    let mut oracle = DamageOracle::default();
    let label = format!("smooth (scale {scale})");
    oracle.step(&mut page, &format!("{label}: first"));
    let frames = |page: &mut Page, oracle: &mut DamageOracle, n: usize, what: &str| {
        for i in 0..n {
            page.run_event_loop(Duration::from_micros(16_667), Duration::from_secs(10));
            oracle.step(page, &format!("{label}: {what}, frame {i}"));
        }
    };
    let script = "scrollTo({top: 1500, behavior: 'smooth'}); \
                  document.querySelector('.box').scrollTo({top: 60, behavior: 'smooth'}); 0";
    page.evaluate(script, JsonForm::Strict).unwrap();
    frames(
        &mut page,
        &mut oracle,
        75,
        "a script scroll of the viewport and a box",
    );
    page.wheel(300.0, 300.0, 0.0, 120.0);
    frames(&mut page, &mut oracle, 20, "a notch");
    page.wheel(300.0, 300.0, 0.0, 120.0);
    page.run_event_loop(Duration::from_millis(30), Duration::from_secs(10));
    page.wheel(300.0, 300.0, 0.0, 120.0);
    frames(&mut page, &mut oracle, 20, "three notches");
    page.key_down(&Key::PageDown, Modifiers::NONE);
    page.key_up(&Key::PageDown, Modifiers::NONE);
    frames(&mut page, &mut oracle, 12, "page down");
    page.evaluate(
        "scrollTo({top: 0, behavior: 'smooth'}); 0",
        JsonForm::Strict,
    )
    .unwrap();
    // An instant scroll in the middle of the animation.
    frames(&mut page, &mut oracle, 20, "a scroll to the top");
    page.scroll_to(Point::new(0.0, 640.0));
    frames(&mut page, &mut oracle, 3, "a scroll that stops it");
    check_moved(&label, &oracle, 40);
    format!("{label}: {}", oracle.summary())
}

#[test]
fn smooth_scrolls_of_scripts_the_wheel_and_the_keys() {
    for summary in on_page_threads([1.0, 1.25, 2.0].map(|scale| move || smooth_scrolls(scale))) {
        eprintln!("{summary}");
    }
}

/// Scroll snapping (M28 step 9): the viewport snaps to the sections (`proximity`) and the
/// boxes (`.box`) snap to their paragraphs (`mandatory`). Scripts, the wheel and the keys move
/// both, with the move to the snap position after a notch; a new layout moves the container to
/// its element again. Each frame equals a full render.
fn snap_scrolls(scale: f32) -> String {
    let html = boxes(
        ".box{height:90px;scroll-snap-type:y mandatory}.box p{scroll-snap-align:start;margin:0;\
         height:40px}html{scroll-snap-type:y proximity}section{scroll-snap-align:start}",
    );
    let mut page = open(&html, scale);
    page.set_smooth_user_scroll(true);
    let mut oracle = DamageOracle::default();
    // The boxes have fractional heights: the sticky heading at half a device px can be one px
    // away, which shows in the row under it (up to 207 px).
    oracle.sampled = 200;
    let label = format!("snap (scale {scale})");
    oracle.step(&mut page, &format!("{label}: first"));
    let frames = |page: &mut Page, oracle: &mut DamageOracle, n: usize, what: &str| {
        for i in 0..n {
            page.run_event_loop(Duration::from_micros(16_667), Duration::from_secs(10));
            oracle.step(page, &format!("{label}: {what}, frame {i}"));
        }
    };
    let eval = |page: &mut Page, js: &str| {
        page.evaluate(js, JsonForm::Strict).unwrap();
    };
    // Scripts: to a place between two positions, at once and smoothly, and by a delta.
    eval(
        &mut page,
        "scrollTo(0, 1000); document.querySelector('.box').scrollTo(0, 50); 0",
    );
    frames(&mut page, &mut oracle, 2, "scripts");
    // The box has snapped to its second paragraph (50 px is nearer to 40 than to 80).
    assert_eq!(
        common::value(&mut page, "document.querySelector('.box').scrollTop"),
        "40"
    );
    eval(&mut page, "scrollBy({top: 300, behavior: 'smooth'}); 0");
    frames(&mut page, &mut oracle, 40, "a smooth scrollBy");
    eval(
        &mut page,
        "document.querySelector('.box').scrollTo({top: 70, behavior: 'smooth'}); 0",
    );
    frames(&mut page, &mut oracle, 20, "a smooth scroll of a box");
    // The wheel: a notch on the page, three on the box, and the moves to the snap positions.
    page.wheel(795.0, 300.0, 0.0, 120.0);
    frames(&mut page, &mut oracle, 30, "a notch on the page");
    let at = common::value(
        &mut page,
        "(() => { const r = document.querySelector('.box').getBoundingClientRect(); \
         return [r.left + 20, r.top + 20] })()",
    );
    let at: Vec<f32> = serde_json::from_str(&at).unwrap();
    let (x, y) = (at[0], at[1]);
    for _ in 0..3 {
        page.wheel(x, y, 0.0, 120.0);
        page.run_event_loop(Duration::from_millis(30), Duration::from_secs(10));
    }
    frames(&mut page, &mut oracle, 30, "three notches on a box");
    // Keys on the box: to the next positions, and the end.
    page.click(x, y);
    for key in [Key::ArrowDown, Key::PageDown, Key::ArrowUp, Key::End] {
        page.key_down(&key, Modifiers::NONE);
        page.key_up(&key, Modifiers::NONE);
        frames(&mut page, &mut oracle, 20, &format!("{key:?}"));
    }
    // A new layout: the container stays on its paragraph.
    eval(
        &mut page,
        "document.querySelector('.box p').style.height = '55px'; 0",
    );
    frames(&mut page, &mut oracle, 3, "a new layout");
    check_moved(&label, &oracle, 30);
    format!("{label}: {}", oracle.summary())
}

#[test]
fn snap_scrolls_of_scripts_the_wheel_and_the_keys() {
    for summary in on_page_threads([1.0, 1.25, 2.0].map(|scale| move || snap_scrolls(scale))) {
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
    // A fixed box covers the viewport of the Craigslist page; most of the
    // video.js page draws anew (masks and transforms).
    let moves = match name {
        "craigslist-posting" => 0,
        "videojs" => 2,
        _ => 7,
    };
    check_moved(&label, &oracle, moves);
    Some(format!("{label}: {}", oracle.summary()))
}

#[test]
fn scrolls_of_page_fixtures() {
    for scale in [1.0, 1.1, 1.25, 2.0] {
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
