//! Tests of the emoji of macOS in the rasterizer: they are pictures, not
//! masks.

use swb_layout::PositionedGlyph;
use swb_text::{FamilyName, FontContext, FontQuery, GenericFamily, ShapeOptions};

use super::*;

/// "😀😀" at 24 px with the pen at (10, 40): two pictures of 24 px whose
/// bottom is 3 px below the baseline.
fn emoji(fonts: &mut FontContext, color: Rgba) -> DisplayItem {
    let families = [FamilyName::Generic(GenericFamily::SansSerif)];
    let text = "😀😀";
    let runs = fonts.itemize(text, &FontQuery::new(&families));
    let font = runs.first().expect("a run").font;
    let shaped = fonts.shape(font, 24.0, text, &ShapeOptions::default());
    let mut x = 0.0;
    let glyphs: Vec<PositionedGlyph> = shaped
        .glyphs
        .iter()
        .map(|g| {
            let glyph = PositionedGlyph {
                id: g.glyph,
                x,
                y: 0.0,
            };
            x += g.x_advance;
            glyph
        })
        .collect();
    DisplayItem::Text {
        origin: Point::new(10.0, 40.0),
        font,
        size: 24.0,
        glyphs: glyphs.into(),
        color,
        smoothing: swb_text::Smoothing::NONE,
    }
}

fn params() -> RasterParams {
    RasterParams {
        scroll: Point::default(),
        viewport_scroll: Point::default(),
        scale: 1.0,
    }
}

fn white() -> Pixmap {
    let mut pixmap = Pixmap::new(100, 60).unwrap();
    pixmap.fill(tiny_skia::Color::WHITE);
    pixmap
}

fn draw(items: Vec<DisplayItem>, fonts: &mut FontContext) -> Pixmap {
    let mut target = white();
    rasterize(
        &DisplayList { items },
        &mut target,
        params(),
        fonts,
        &NoImages,
    );
    target
}

/// The red, green and blue of a pixel.
fn at(p: &Pixmap, x: u32, y: u32) -> [u8; 3] {
    let c = p.pixel(x, y).unwrap();
    [c.red(), c.green(), c.blue()]
}

const WHITE: [u8; 3] = [255; 3];

#[test]
fn emoji_are_yellow_faces_next_to_each_other() {
    let mut fonts = FontContext::system();
    let item = emoji(&mut fonts, Rgba::rgb(0, 0, 255));
    let p = draw(vec![item], &mut fonts);
    // The forehead of each face: yellow, whatever the color of the text.
    for x in [22, 46] {
        let [r, g, b] = at(&p, x, 23);
        assert!(r > 200 && g > 150 && b < 220, "{:?} at {x}", [r, g, b]);
    }
    for (x, y) in [(8, 30), (60, 30), (22, 17), (22, 45)] {
        assert_eq!(at(&p, x, y), WHITE, "outside, at ({x}, {y})");
    }
}

#[test]
fn the_alpha_of_the_text_and_of_a_group_fade_emoji() {
    let mut fonts = FontContext::system();
    let half = Rgba {
        a: 128,
        ..Rgba::BLACK
    };
    let item = emoji(&mut fonts, half);
    let text = draw(vec![item], &mut fonts);
    let item = emoji(&mut fonts, Rgba::BLACK);
    let full = draw(vec![item.clone()], &mut fonts);
    let group = draw(
        vec![
            DisplayItem::PushOpacity {
                opacity: 0.5,
                blend: MixBlendMode::Normal,
                bounds: Rect::new(0.0, 0.0, 100.0, 60.0),
                fixed_bounds: None,
                escapes_clips: false,
            },
            item,
            DisplayItem::PopOpacity,
        ],
        &mut fonts,
    );
    let blue = |p: &Pixmap| i32::from(at(p, 22, 23)[2]);
    let expected = i32::midpoint(255, blue(&full));
    for p in [&text, &group] {
        assert!((blue(p) - expected).abs() <= 3, "{} {expected}", blue(p));
    }
}

#[test]
fn a_clip_and_a_raster_of_parts_and_strips_cut_emoji() {
    let mut fonts = FontContext::system();
    let item = emoji(&mut fonts, Rgba::BLACK);
    let full = draw(vec![item.clone()], &mut fonts);
    let clip = Rect::new(0.0, 0.0, 30.0, 60.0);
    let clipped = draw(
        vec![
            DisplayItem::PushClip(clip),
            item.clone(),
            DisplayItem::PopClip,
        ],
        &mut fonts,
    );
    let list = DisplayList { items: vec![item] };
    let mut part = white();
    rasterize_region(
        &list,
        &mut part,
        params(),
        &[PixelRect::from_edges(0, 0, 30, 60)],
        Some(Rgba::WHITE),
        &mut fonts,
        &NoImages,
    );
    for y in 0..60 {
        for x in 0..100 {
            let expected = if x < 30 { at(&full, x, y) } else { WHITE };
            assert_eq!(at(&clipped, x, y), expected, "clip, ({x}, {y})");
            assert_eq!(at(&part, x, y), expected, "part, ({x}, {y})");
        }
    }
    let mut strips = white();
    rasterize_in_strips(&list, &mut strips, params(), 7, &mut fonts, &NoImages);
    assert_eq!(strips.data(), full.data(), "strips of 7 rows");
}
