//! Overlay scroll indicators: a thin thumb along the right edge (vertical
//! scrolling) and the bottom edge (horizontal scrolling) of a scrollport
//! that the user can scroll. Its length shows the visible part of the
//! content and its position the scroll offset. The indicators take no
//! layout space and cannot be dragged.
//!
//! Only the GUI draws them (`Scrolling::indicators`): Chromium's headless
//! shell, which makes the reference screenshots, hides scrollbars. Scroll
//! containers get them in the display list (inside their clip, above
//! their content); the viewport gets the same indicator drawn over the
//! page by the engine (ADR 0019).
//!
//! `scrollbar-width: none` on a scroll container (on the root element for
//! the viewport) hides its indicators; scrolling still works. `thin` is
//! drawn as `auto`: the indicator is already thin. `scrollbar-color` sets
//! the color of the thumb; an overlay indicator has no track, so the color of
//! the track shows nothing (Chromium 148 draws no scroll bar in its headless
//! shell, so the colors have no reference; ADR 0077 section 3).
//!
//! The resize handle of a text area is not an indicator: see
//! `resize_handle.rs`.

use swb_layout::{BoxFragment, Point, Rect, ScrollOffsets, Size, scroll_range};
use swb_style::{BorderStyle, Overflow, Rgba, ScrollbarWidth};

use crate::display_list::DisplayItem;

/// The thickness of a thumb in CSS px.
const THICKNESS: f32 = 5.0;

/// The distance of a thumb from the edges of the scrollport.
const MARGIN: f32 = 2.0;

/// The shortest thumb.
const MIN_LENGTH: f32 = 20.0;

/// The fill of a thumb: dark, so that it shows on light content.
const FILL: Rgba = Rgba::new(0, 0, 0, 115);

/// The outline of a thumb: light, so that it shows on dark content.
const OUTLINE: Rgba = Rgba::new(255, 255, 255, 150);

/// The indicators of a scrollport (`port`, in the coordinates of the
/// display list) whose content has the size `content` and is scrolled to
/// `offset`. `user_x` and `user_y` say on which axes the user can scroll
/// (not with `overflow: hidden`). Nothing is drawn on an axis without a
/// scroll range or where the port is too small. `colors` is the used
/// `scrollbar-color` (the thumb and the track), `None` for `auto`.
pub(crate) fn scroll_indicators(
    port: Rect,
    content: Size,
    offset: Point,
    (user_x, user_y): (bool, bool),
    colors: Option<[Rgba; 2]>,
) -> Vec<DisplayItem> {
    // The scroll range in whole pixels, as the engine scrolls.
    let max = scroll_range(content, Size::new(port.width, port.height));
    scroll_indicators_in(port, content, offset, max, (user_x, user_y), colors)
}

/// [`scroll_indicators`] with the scroll range `max` that the caller scrolls
/// by: the viewport of a page at a device scale other than 1 scrolls in whole
/// device px, so its range is not whole CSS px (ADR 0063 section 6).
pub fn scroll_indicators_in(
    port: Rect,
    content: Size,
    offset: Point,
    max: Point,
    user: (bool, bool),
    colors: Option<[Rgba; 2]>,
) -> Vec<DisplayItem> {
    let [horizontal, vertical] = scroll_thumbs(port, content, offset, max, user, colors);
    let both = [vertical, horizontal].into_iter().flatten();
    both.flat_map(|thumb| thumb.items).collect()
}

/// The indicator of one axis.
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollThumb {
    /// What it draws.
    pub items: Vec<DisplayItem>,
    /// How far it moves along the axis for each px of the scroll offset.
    pub travel: f32,
}

/// The indicators of [`scroll_indicators_in`]: the horizontal and the vertical one.
pub fn scroll_thumbs(
    port: Rect,
    content: Size,
    offset: Point,
    max: Point,
    (user_x, user_y): (bool, bool),
    colors: Option<[Rgba; 2]>,
) -> [Option<ScrollThumb>; 2] {
    let has_y = user_y && max.y > 0.0;
    let has_x = user_x && max.x > 0.0;
    // Both thumbs leave the corner free.
    let corner = |other: bool| if other { THICKNESS + MARGIN } else { 0.0 };
    let vertical = || {
        let track = port.height - 2.0 * MARGIN - corner(has_x);
        let (start, length) = thumb(track, port.height, content.height, offset.y, max.y)?;
        let x = port.right() - MARGIN - THICKNESS;
        let rect = Rect::new(x, port.y + MARGIN + start, THICKNESS, length);
        Some(ScrollThumb {
            items: thumb_items(colors, rect),
            travel: (track - length) / max.y,
        })
    };
    let horizontal = || {
        let track = port.width - 2.0 * MARGIN - corner(has_y);
        let (start, length) = thumb(track, port.width, content.width, offset.x, max.x)?;
        let y = port.bottom() - MARGIN - THICKNESS;
        let rect = Rect::new(port.x + MARGIN + start, y, length, THICKNESS);
        Some(ScrollThumb {
            items: thumb_items(colors, rect),
            travel: (track - length) / max.x,
        })
    };
    [
        has_x.then(horizontal).flatten(),
        has_y.then(vertical).flatten(),
    ]
}

/// The indicators of scroll container `b` (border box `rect` in the
/// coordinates of the display list). None for other boxes and for
/// pseudo-element boxes, which cannot be scrolled.
pub(crate) fn element_scroll_indicators(
    b: &BoxFragment,
    rect: Rect,
    offsets: &dyn ScrollOffsets,
) -> Vec<DisplayItem> {
    let (Some(overflow), Some(_)) = (b.scrollable_overflow, b.scroll_node()) else {
        return Vec::new();
    };
    // `scrollbar-width: none` hides the indicator; scrolling still works.
    if b.style.scrollbar_width == ScrollbarWidth::None {
        return Vec::new();
    }
    scroll_indicators(
        rect.inset(&b.border),
        Size::new(overflow.width, overflow.height),
        b.scroll_offset(offsets),
        (
            b.style.overflow_x != Overflow::Hidden,
            b.style.overflow_y != Overflow::Hidden,
        ),
        b.style.scrollbar_colors(),
    )
}

/// The start and length of a thumb in a track of `track` px, for a view of
/// `view` px of `content` px scrolled to `offset` (of at most `max`).
/// `None` if the track is too short for a thumb.
fn thumb(track: f32, view: f32, content: f32, offset: f32, max: f32) -> Option<(f32, f32)> {
    // False also for NaN.
    let usable = track >= 2.0 * THICKNESS && content > 0.0 && max > 0.0;
    if !usable {
        return None;
    }
    let length = (track * view / content).clamp(MIN_LENGTH.min(track), track);
    let start = (track - length) * (offset / max).clamp(0.0, 1.0);
    Some((start, length))
}

fn thumb_items(colors: Option<[Rgba; 2]>, rect: Rect) -> Vec<DisplayItem> {
    let radius = (THICKNESS / 2.0, THICKNESS / 2.0);
    let mut items = vec![DisplayItem::Rect {
        rect,
        radii: [radius; 4],
        color: colors.map_or(FILL, |[thumb, _]| thumb),
    }];
    // The outline is for the contrast of the own color.
    if colors.is_none() {
        items.push(DisplayItem::Border {
            rect,
            widths: [1.0; 4],
            colors: [OUTLINE; 4],
            styles: [BorderStyle::Solid; 4],
            radii: [radius; 4],
        });
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rects(items: &[DisplayItem]) -> Vec<Rect> {
        items
            .iter()
            .filter_map(|i| match i {
                DisplayItem::Rect { rect, .. } => Some(*rect),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_colors_of_the_page_replace_the_own_ones() {
        let port = Rect::new(0.0, 0.0, 100.0, 100.0);
        let colors = Some([Rgba::new(1, 2, 3, 255), Rgba::new(4, 5, 6, 255)]);
        let tall = Size::new(100.0, 400.0);
        let items = scroll_indicators(port, tall, Point::default(), (true, true), colors);
        let [DisplayItem::Rect { color, .. }] = items.as_slice() else {
            panic!("{items:?}");
        };
        assert_eq!(*color, Rgba::new(1, 2, 3, 255));
    }

    #[test]
    fn thumb_length_and_position_follow_the_scroll_offset() {
        let port = Rect::new(0.0, 0.0, 100.0, 104.0);
        let content = Size::new(100.0, 400.0);
        let top = rects(&scroll_indicators(
            port,
            content,
            Point::default(),
            (true, true),
            None,
        ));
        // The track is 100 px; the view shows 104 of 400 px.
        assert_eq!(top, vec![Rect::new(93.0, 2.0, 5.0, 26.0)]);
        let bottom = rects(&scroll_indicators(
            port,
            content,
            Point::new(0.0, 296.0),
            (true, true),
            None,
        ));
        assert_eq!(bottom, vec![Rect::new(93.0, 76.0, 5.0, 26.0)]);
    }

    #[test]
    fn a_range_that_is_not_whole_css_px_places_the_thumb_by_it() {
        // A page under a zoom scrolls in whole device px: its range is
        // 296.4 CSS px here, not the 296 of whole CSS px (ADR 0063 section 6).
        let port = Rect::new(0.0, 0.0, 100.0, 104.0);
        let content = Size::new(100.0, 400.4);
        let range = Point::new(0.0, 296.4);
        let middle = rects(&scroll_indicators_in(
            port,
            content,
            Point::new(0.0, 148.2),
            range,
            (true, true),
            None,
        ));
        // Half of the range: half of the track's free 74 px.
        assert_eq!(middle.len(), 1);
        assert!((middle[0].y - (2.0 + 37.0)).abs() < 0.05, "{middle:?}");
        let end = rects(&scroll_indicators_in(
            port,
            content,
            Point::new(0.0, 296.4),
            range,
            (true, true),
            None,
        ));
        assert!((end[0].y - 76.0).abs() < 0.05, "{end:?}");
    }

    #[test]
    fn no_indicator_without_a_user_scroll_range() {
        let port = Rect::new(0.0, 0.0, 100.0, 100.0);
        let tall = Size::new(100.0, 400.0);
        assert_eq!(
            scroll_indicators(port, tall, Point::default(), (true, false), None),
            Vec::new()
        );
        assert_eq!(
            scroll_indicators(port, port_size(port), Point::default(), (true, true), None),
            Vec::new()
        );
        // 0.4 px more than the port: no range in whole pixels.
        let almost = Size::new(100.0, 100.4);
        assert_eq!(
            scroll_indicators(port, almost, Point::default(), (true, true), None),
            Vec::new()
        );
        // Too small for a thumb.
        let tiny = Rect::new(0.0, 0.0, 10.0, 10.0);
        assert_eq!(
            scroll_indicators(tiny, tall, Point::default(), (true, true), None),
            Vec::new()
        );
        // Non-finite sizes draw nothing.
        let nan = Size::new(f32::NAN, f32::NAN);
        assert_eq!(
            scroll_indicators(port, nan, Point::default(), (true, true), None),
            Vec::new()
        );
    }

    #[test]
    fn two_thumbs_leave_the_corner_free() {
        let port = Rect::new(0.0, 0.0, 100.0, 100.0);
        let items = scroll_indicators(
            port,
            Size::new(400.0, 400.0),
            Point::default(),
            (true, true),
            None,
        );
        let r = rects(&items);
        assert_eq!(r.len(), 2);
        assert!(r[0].bottom() <= 100.0 - THICKNESS - MARGIN);
        assert!(r[1].right() <= 100.0 - THICKNESS - MARGIN);
    }

    fn port_size(r: Rect) -> Size {
        Size::new(r.width, r.height)
    }
}
