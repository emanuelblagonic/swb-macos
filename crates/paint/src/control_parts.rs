//! The boxes inside of form controls: the icon of a date or time field, the arrows
//! of a number field and the swatch of a color field (ADR 0195; measured with
//! Chrome 159 on macOS).

use std::sync::Arc;

use swb_layout::{ControlPart, Point, Rect};
use swb_style::{BackgroundRepeatKeyword, BorderStyle, ComputedStyle, Rgba};

use crate::display_list::{DisplayItem, SpinState};

/// The background and the arrows of a number field, and of the half that the
/// pointer is over or presses.
const SPIN: (Rgba, Rgba) = (Rgba::rgb(0xF1, 0xF1, 0xF1), Rgba::rgb(0x50, 0x50, 0x50));
const SPIN_HOVERED: (Rgba, Rgba) = (Rgba::rgb(0xD2, 0xD2, 0xD2), Rgba::BLACK);
const SPIN_PRESSED: (Rgba, Rgba) = (Rgba::rgb(0x78, 0x78, 0x78), Rgba::WHITE);

/// The width and height of an arrow of a number field.
const ARROW: (f32, f32) = (5.0, 3.0);

/// The items that draw `part`, except for the background and the border of its
/// box. `content` is its content box; `spin` is what the pointer does with the
/// arrows.
pub(crate) fn items(
    part: ControlPart,
    style: &ComputedStyle,
    content: Rect,
    spin: Option<SpinState>,
) -> Vec<DisplayItem> {
    let mut items = Vec::new();
    match part {
        ControlPart::Calendar if shows_icon(style) => calendar(&mut items, square(content)),
        ControlPart::Clock if shows_icon(style) => clock(&mut items, square(content)),
        ControlPart::Spin => arrows(&mut items, content, spin),
        ControlPart::Calendar | ControlPart::Clock | ControlPart::Swatch(_) => {}
    }
    items
}

/// True if the icon shows. In Chrome it is the background image of its box, so
/// an author's `background` takes it away: the user-agent style sheet marks the
/// icon with `background-repeat: no-repeat`, which the shorthand resets.
fn shows_icon(style: &ComputedStyle) -> bool {
    let no_repeat = BackgroundRepeatKeyword::NoRepeat;
    style.background_image.iter().all(Option::is_none)
        && style.background_repeat.first() == Some(&(no_repeat, no_repeat))
}

/// The largest square at the top left of `r`: pages stretch the box of the icon over
/// the field, and the icon stays there.
fn square(r: Rect) -> Rect {
    let size = r.width.min(r.height);
    Rect::new(r.x, r.y, size, size)
}

/// A sheet of a calendar: a frame with a thick top edge and two pins.
fn calendar(items: &mut Vec<DisplayItem>, r: Rect) {
    // The sheet is 20 units wide and, with the pins, 22 units high.
    let unit = r.width / 25.6;
    let (x, y) = (r.x + 2.8 * unit, r.y + 1.8 * unit);
    let edge = 2.0 * unit;
    items.push(DisplayItem::Border {
        rect: Rect::new(x, y + edge, 20.0 * unit, 20.0 * unit),
        widths: [5.0 * unit, edge, edge, edge],
        colors: [Rgba::BLACK; 4],
        styles: [BorderStyle::Solid; 4],
        radii: [(edge, edge); 4],
    });
    for pin in [3.0, 15.0] {
        items.push(DisplayItem::Rect {
            rect: Rect::new(x + pin * unit, y, edge, edge),
            radii: [(0.0, 0.0); 4],
            color: Rgba::BLACK,
        });
    }
}

/// The face of a clock with two hands.
fn clock(items: &mut Vec<DisplayItem>, r: Rect) {
    // The face has a diameter of 20 units.
    let unit = r.width / 24.3;
    let center = Point::new(r.x + r.width / 2.0, r.y + r.height / 2.0);
    let radius = 10.0 * unit;
    items.push(DisplayItem::Border {
        rect: Rect::new(
            center.x - radius,
            center.y - radius,
            2.0 * radius,
            2.0 * radius,
        ),
        widths: [2.0 * unit; 4],
        colors: [Rgba::BLACK; 4],
        styles: [BorderStyle::Solid; 4],
        radii: [(radius, radius); 4],
    });
    let at = |x: f32, y: f32| Point::new(center.x + x * unit, center.y + y * unit);
    items.push(DisplayItem::Polyline {
        points: Arc::from([at(-0.25, -5.0), at(-0.25, 0.55), at(4.65, 3.5)]),
        width: 1.5 * unit,
        color: Rgba::BLACK,
    });
}

/// The two arrows of a number field, each in its half of `r`.
fn arrows(items: &mut Vec<DisplayItem>, r: Rect, state: Option<SpinState>) {
    let half = r.height / 2.0;
    for up in [true, false] {
        let (background, color) = match state {
            Some(state) if state.up == up && state.pressed => SPIN_PRESSED,
            Some(state) if state.up == up => SPIN_HOVERED,
            _ => SPIN,
        };
        let y = if up { r.y } else { r.y + half };
        items.push(DisplayItem::Rect {
            rect: Rect::new(r.x, y, r.width, half),
            radii: [(0.0, 0.0); 4],
            color: background,
        });
        // A triangle: one edge of a box without a content, between two edges that
        // do not show.
        let (width, height) = ARROW;
        let clear = Rgba::TRANSPARENT;
        items.push(DisplayItem::Border {
            rect: Rect::new(
                r.x + (r.width - width) / 2.0,
                y + (half - height) / 2.0,
                width,
                height,
            ),
            widths: if up {
                [0.0, width / 2.0, height, width / 2.0]
            } else {
                [height, width / 2.0, 0.0, width / 2.0]
            },
            colors: if up {
                [clear, clear, color, clear]
            } else {
                [color, clear, clear, clear]
            },
            styles: [BorderStyle::Solid; 4],
            radii: [(0.0, 0.0); 4],
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_goes_with_the_background_of_its_box() {
        let r = Rect::new(0.0, 0.0, 13.0, 13.0);
        let mut style = (*ComputedStyle::initial()).clone();
        // `background: none` in a page: the initial `background-repeat`.
        assert_eq!(items(ControlPart::Calendar, &style, r, None), Vec::new());
        let no_repeat = BackgroundRepeatKeyword::NoRepeat;
        style.background_repeat = Arc::from([(no_repeat, no_repeat)]);
        assert_eq!(items(ControlPart::Calendar, &style, r, None).len(), 3);
        assert_eq!(items(ControlPart::Clock, &style, r, None).len(), 2);
        style.background_image = Arc::from([Some(swb_style::Image::Url("x:y".into()))]);
        assert_eq!(items(ControlPart::Clock, &style, r, None), Vec::new());
    }

    #[test]
    fn the_arrow_under_the_pointer_is_darker() {
        let r = Rect::new(0.0, 0.0, 11.0, 15.0);
        let style = ComputedStyle::initial();
        let state = SpinState {
            up: false,
            pressed: true,
        };
        let backgrounds: Vec<Rgba> = items(ControlPart::Spin, &style, r, Some(state))
            .iter()
            .filter_map(|item| match item {
                DisplayItem::Rect { color, .. } => Some(*color),
                _ => None,
            })
            .collect();
        assert_eq!(backgrounds, [SPIN.0, SPIN_PRESSED.0]);
    }
}
