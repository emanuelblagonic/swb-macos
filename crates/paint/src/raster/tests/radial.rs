//! Tests of the radial gradient items: where the pixels go (the box, the
//! clip, tiles, the device scale) and a mask layer. The shading itself is
//! tested in `raster/radial.rs`.

use swb_style::{Color, GradientItem, LengthPercentage, RadialGradient, RadialShape, RadialSize};

use super::*;

fn gradient(size: Option<RadialSize>, repeating: bool) -> Arc<RadialGradient> {
    Arc::new(RadialGradient {
        shape: Some(RadialShape::Circle),
        size,
        interpolation: None,
        position: None,
        items: vec![
            GradientItem::Stop(Color::Rgba(Rgba::BLACK), None),
            GradientItem::Stop(Color::Rgba(Rgba::WHITE), None),
        ],
        repeating,
    })
}

fn item(rect: Rect, tile: Rect, clip: Rect, gradient: Arc<RadialGradient>) -> DisplayItem {
    DisplayItem::RadialGradient {
        rect,
        tile,
        clip,
        gradient,
        current_color: Rgba::BLACK,
    }
}

fn closest_side() -> RadialSize {
    RadialSize::Extent(swb_style::RadialExtent::ClosestSide)
}

#[test]
fn a_radial_gradient_fills_its_box_from_the_center() {
    let area = Rect::new(10.0, 10.0, 80.0, 80.0);
    let p = render(vec![item(
        area,
        area,
        area,
        gradient(Some(closest_side()), false),
    )]);
    // Black in the center, white from the radius (40 px) on, the page
    // outside the box.
    assert!(rgb(&p, 50, 50).0 < 8, "{:?}", rgb(&p, 50, 50));
    assert!(
        (120..136).contains(&rgb(&p, 70, 50).0),
        "{:?}",
        rgb(&p, 70, 50)
    );
    assert_eq!(rgb(&p, 89, 89), (255, 255, 255));
    assert_eq!(rgb(&p, 5, 50), (255, 255, 255));
    assert_eq!(rgb(&p, 95, 50), (255, 255, 255));
}

#[test]
fn the_clip_limits_the_paint_not_the_geometry() {
    let area = Rect::new(10.0, 10.0, 80.0, 80.0);
    let clip = Rect::new(50.0, 10.0, 40.0, 80.0);
    let p = render(vec![item(
        area,
        area,
        clip,
        gradient(Some(closest_side()), false),
    )]);
    // The center (50, 50) is the left edge of the clip: still black.
    assert!(rgb(&p, 50, 50).0 < 8);
    assert_eq!(rgb(&p, 30, 50), (255, 255, 255));
    assert!((120..136).contains(&rgb(&p, 70, 50).0));
}

#[test]
fn tiles_repeat_the_whole_gradient() {
    let area = Rect::new(0.0, 0.0, 80.0, 80.0);
    // Four 40 px tiles (copies drawn one by one), and 400 of 4 px (one tile
    // rendered and repeated): the center of each tile is dark.
    for (size, count) in [(40_u32, 2_u32), (4, 20)] {
        let tile = Rect::new(0.0, 0.0, size as f32, size as f32);
        let p = render(vec![item(area, tile, area, gradient(None, false))]);
        for row in [0, count - 1] {
            for column in [0, count - 1] {
                let (x, y) = (column * size + size / 2, row * size + size / 2);
                let darkest = rgb(&p, x, y).0.min(rgb(&p, x - 1, y - 1).0);
                assert!(darkest < 90, "tile {column},{row} at {size}: {darkest}");
            }
        }
        // The corner of a tile is lighter than its center.
        assert!(rgb(&p, size - 1, size - 1).0 > rgb(&p, size / 2, size / 2).0 + 30);
    }
}

#[test]
fn a_radial_gradient_at_scale_two_has_the_same_shape() {
    let area = Rect::new(10.0, 10.0, 80.0, 80.0);
    let items = || {
        vec![item(
            area,
            area,
            area,
            gradient(Some(closest_side()), false),
        )]
    };
    let one = render(items());
    let two = render_with(items(), 2.0, &NoImages);
    // The device pixel (2x, 2y) of the 2x target is where the 1x pixel
    // (x, y) is.
    for (x, y) in [(50, 50), (60, 50), (70, 50), (50, 70), (30, 30)] {
        let a = i32::from(rgb(&one, x, y).0);
        let b = i32::from(rgb(&two, 2 * x, 2 * y).0);
        assert!((a - b).abs() <= 4, "({x}, {y}): {a} against {b}");
    }
}

#[test]
fn a_repeating_gradient_with_a_period_below_a_pixel_stays_bounded() {
    let g = Arc::new(RadialGradient {
        shape: Some(RadialShape::Circle),
        size: Some(closest_side()),
        interpolation: None,
        position: None,
        items: vec![
            GradientItem::Stop(Color::Rgba(Rgba::BLACK), Some(LengthPercentage::Px(0.0))),
            GradientItem::Stop(Color::Rgba(Rgba::WHITE), Some(LengthPercentage::Px(0.001))),
        ],
        repeating: true,
    });
    let area = Rect::new(0.0, 0.0, 100.0, 100.0);
    let p = render(vec![item(area, area, area, g)]);
    // Every pixel is a gray (black to white): the box is painted.
    for (x, y) in [(20, 20), (50, 50), (99, 3)] {
        let (r, g, b) = rgb(&p, x, y);
        assert!(r == g && g == b, "({x}, {y}): {r} {g} {b}");
    }
}

#[test]
fn a_radial_mask_layer_masks_by_its_alpha() {
    // Opaque in the center, transparent from the radius on.
    let g = Arc::new(RadialGradient {
        shape: Some(RadialShape::Circle),
        size: Some(closest_side()),
        interpolation: None,
        position: None,
        items: vec![
            GradientItem::Stop(Color::Rgba(Rgba::BLACK), None),
            GradientItem::Stop(Color::Rgba(Rgba::TRANSPARENT), None),
        ],
        repeating: false,
    });
    let area = Rect::new(20.0, 20.0, 40.0, 40.0);
    let layer = mask_layer(MaskLayerImage::RadialGradient {
        gradient: g,
        current_color: Rgba::BLACK,
        area,
        tile: area,
    });
    let p = render(masked_square(vec![layer]));
    // The square shows in the center and fades toward the circle's edge.
    let (red, green, _) = rgb(&p, 40, 40);
    assert!(red == 255 && green < 20, "{:?}", rgb(&p, 40, 40));
    assert_eq!(rgb(&p, 21, 21), (255, 255, 255));
    let (_, g, _) = rgb(&p, 55, 40);
    assert!(g > 150, "faded: {g}");
}
