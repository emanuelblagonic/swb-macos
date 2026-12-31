//! The look of form controls: Chromium's light theme (measured with
//! Chromium 148 on Linux), the select arrow and the text caret.
//!
//! A control with the native look ([`ControlContent::native`]) is drawn
//! instead of its CSS background and border:
//!
//! - text fields, text areas and selects: the background, and a 1 px
//!   border in the border color without its corner pixels (on macOS with
//!   round corners);
//! - buttons: the background and a 1 px border with a 3 px radius;
//! - checkboxes: a 13 px box with a 3 px radius, white with a gray border,
//!   or filled with the accent color (2 px radius) and a white check mark;
//! - radio buttons: a circle with a gray border, or with an accent border
//!   and an accent dot.
//!
//! A select gets its arrow, unless it has `appearance: none`. Sliders,
//! `<progress>` and `<meter>` are a round track with the filled part.

use std::sync::Arc;

use swb_layout::{ControlContent, ControlKind, MeterLevel, Point, Rect};
use swb_style::{Appearance, BorderStyle, ComputedStyle, Direction, Rgba};

use crate::display_list::DisplayItem;

/// The accent color of checked checkboxes and radio buttons.
const ACCENT: Rgba = Rgba::rgb(0x00, 0x75, 0xFF);

/// The border of checkboxes and radio buttons.
const CHECKBOX_BORDER: Rgba = Rgba::rgb(0x76, 0x76, 0x76);

/// The border and the fill of disabled checkboxes and radio buttons
/// (Chromium's colors at 30 % opacity).
const DISABLED_BORDER: Rgba = Rgba::new(0x76, 0x76, 0x76, 77);
const DISABLED_FILL: Rgba = Rgba::new(0xEF, 0xEF, 0xEF, 77);

/// What is dark on or beside an accent color without contrast to the light
/// parts, and the border of a dark track (Chrome 159 on macOS).
const DARK: Rgba = Rgba::rgb(0x3B, 0x3B, 0x3B);
const DARK_BORDER: Rgba = Rgba::rgb(0x85, 0x85, 0x85);

/// macOS has the look of Chrome there.
const MAC: bool = cfg!(target_os = "macos");

/// The corner radius of fields and selects on macOS (Chrome 159).
const FIELD_RADIUS: f32 = 2.5;

/// Sliders, `<progress>` and `<meter>` (measured with Chrome 159 on macOS):
/// the thumb and the track of a slider, the colors of the track, and the
/// accent color of a disabled slider.
const RANGE_THUMB: f32 = 16.0;
const TRACK: f32 = 8.0;
const TRACK_FILL: Rgba = Rgba::rgb(0xEF, 0xEF, 0xEF);
const TRACK_BORDER: Rgba = Rgba::new(0x76, 0x76, 0x76, 128);
const METER_BORDER: Rgba = Rgba::rgb(0xCB, 0xCB, 0xCB);
const DISABLED_ACCENT: Rgba = Rgba::rgb(0xCB, 0xCB, 0xCB);

/// The corner radius of the border of buttons and checkboxes, and of the
/// fill of a checked checkbox (measured).
const RADIUS: f32 = 3.0;
const CHECKED_RADIUS: f32 = 2.0;

/// The items that draw the native look of a control whose border box is
/// `rect` and whose content box is `content` (document coordinates). Empty for
/// controls without the native look, except for the arrow of a select.
pub(crate) fn native_look(
    control: &ControlContent,
    style: &ComputedStyle,
    rect: Rect,
    content: Rect,
) -> Vec<DisplayItem> {
    let mut items = Vec::new();
    if control.native {
        match control.kind {
            ControlKind::Select if MAC && control.disabled => {
                // The computed background stays `Field`.
                rounded(&mut items, DISABLED_FILL, style, rect, FIELD_RADIUS);
            }
            ControlKind::TextField { .. }
            | ControlKind::TextArea { .. }
            | ControlKind::Select
            | ControlKind::Date => {
                if MAC {
                    rounded(&mut items, background(style), style, rect, FIELD_RADIUS);
                } else {
                    field(&mut items, style, rect);
                }
            }
            ControlKind::Button | ControlKind::ButtonElement | ControlKind::Color(_) => {
                rounded(&mut items, background(style), style, rect, RADIUS);
            }
            ControlKind::Checkbox => checkbox(&mut items, control, accent(style), rect),
            ControlKind::Radio => radio(&mut items, control, accent(style), rect),
            ControlKind::File
            | ControlKind::Range { .. }
            | ControlKind::Progress { .. }
            | ControlKind::Meter { .. } => {}
        }
    }
    bar(&mut items, control, style, content);
    if control.kind == ControlKind::Select && style.appearance != Appearance::None {
        arrow(&mut items, style, rect);
    }
    items
}

/// The caret of a focused text control whose border box starts at
/// `origin`.
pub(crate) fn caret(
    control: &ControlContent,
    style: &ComputedStyle,
    origin: Point,
) -> Option<DisplayItem> {
    let caret = control.caret?;
    Some(DisplayItem::Rect {
        rect: caret.translate(origin),
        radii: [(0.0, 0.0); 4],
        color: style.caret_color(),
    })
}

fn background(style: &ComputedStyle) -> Rgba {
    style.background_color.resolve(style.color)
}

fn border_color(style: &ComputedStyle) -> Rgba {
    style.border_top_color.resolve(style.color)
}

/// A text field: the background, and a 1 px border whose corner pixels
/// stay empty.
fn field(items: &mut Vec<DisplayItem>, style: &ComputedStyle, r: Rect) {
    items.push(rect(r, background(style), 0.0));
    let color = border_color(style);
    let inner_w = (r.width - 2.0).max(0.0);
    let inner_h = (r.height - 2.0).max(0.0);
    for side in [
        Rect::new(r.x + 1.0, r.y, inner_w, 1.0),
        Rect::new(r.x + 1.0, r.bottom() - 1.0, inner_w, 1.0),
        Rect::new(r.x, r.y + 1.0, 1.0, inner_h),
        Rect::new(r.right() - 1.0, r.y + 1.0, 1.0, inner_h),
    ] {
        items.push(rect(side, color, 0.0));
    }
}

/// A button, and a field on macOS: the background `fill` and a 1 px border,
/// both with the corner radius `radius`.
fn rounded(items: &mut Vec<DisplayItem>, fill: Rgba, style: &ComputedStyle, r: Rect, radius: f32) {
    items.push(rect(r, fill, radius));
    items.push(ring(r, border_color(style), radius));
}

/// The accent color (`accent-color`, on macOS only), opaque.
fn accent(style: &ComputedStyle) -> Rgba {
    match style.accent_color {
        Some(color) if MAC => {
            let c = color.resolve(style.color);
            let over_white = |v: u8| {
                let (v, a) = (u32::from(v), u32::from(c.a));
                u8::try_from((v * a + 255 * (255 - a) + 127) / 255).unwrap_or(u8::MAX)
            };
            Rgba::rgb(over_white(c.r), over_white(c.g), over_white(c.b))
        }
        _ => ACCENT,
    }
}

/// `light`, or [`DARK`] if the contrast of `accent` to it is below 3 (measured
/// with Chrome 159; the ratio is that of WCAG 2.2,
/// <https://www.w3.org/TR/WCAG22/#dfn-contrast-ratio>).
fn contrasting(accent: Rgba, light: Rgba) -> Rgba {
    let luminance = |c: Rgba| {
        let linear = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.040_45 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    };
    if (luminance(light) + 0.05) / (luminance(accent) + 0.05) >= 3.0 {
        light
    } else {
        DARK
    }
}

/// The fill and the border of the track beside `accent`.
fn track_colors(accent: Rgba) -> (Rgba, Rgba) {
    match contrasting(accent, TRACK_FILL) {
        DARK => (DARK, DARK_BORDER),
        fill => (fill, TRACK_BORDER),
    }
}

fn checkbox(items: &mut Vec<DisplayItem>, control: &ControlContent, accent: Rgba, r: Rect) {
    match (control.checked, control.disabled) {
        (false, disabled) => {
            let (fill, border) = if disabled {
                (DISABLED_FILL, DISABLED_BORDER)
            } else {
                (Rgba::WHITE, CHECKBOX_BORDER)
            };
            items.push(rect(r, fill, RADIUS));
            items.push(ring(r, border, RADIUS));
        }
        (true, disabled) => {
            let (fill, mark) = if disabled {
                (DISABLED_BORDER, Rgba::new(255, 255, 255, 153))
            } else {
                (accent, contrasting(accent, Rgba::WHITE))
            };
            items.push(rect(r, fill, CHECKED_RADIUS));
            // The check mark is derived from Chromium's
            // `ui/native_theme/native_theme_base.cc` (`PaintCheckbox`;
            // Copyright The Chromium Authors, BSD-3-Clause); see
            // `THIRD_PARTY_NOTICES.md`.
            let at = |fx: f32, fy: f32| Point::new(r.x + r.width * fx, r.y + r.height * fy);
            items.push(DisplayItem::Polyline {
                points: Arc::from([at(0.2, 0.5), at(0.4, 0.7), at(0.8, 0.2)]),
                width: r.height * 0.16,
                color: mark,
            });
        }
    }
}

fn radio(items: &mut Vec<DisplayItem>, control: &ControlContent, accent: Rgba, r: Rect) {
    let radius = r.width.min(r.height) / 2.0;
    let border = match (control.checked, control.disabled) {
        (_, true) => DISABLED_BORDER,
        (true, false) => accent,
        (false, false) => CHECKBOX_BORDER,
    };
    let fill = if control.disabled {
        DISABLED_FILL
    } else if control.checked {
        contrasting(accent, Rgba::WHITE)
    } else {
        Rgba::WHITE
    };
    items.push(rect(r, fill, radius));
    items.push(ring(r, border, radius));
    if control.checked {
        let dot = radius * 0.6;
        let center = Point::new(r.x + r.width / 2.0, r.y + r.height / 2.0);
        let dot_rect = Rect::new(center.x - dot, center.y - dot, dot * 2.0, dot * 2.0);
        items.push(rect(dot_rect, border, dot));
    }
}

/// The parts of a slider, a `<progress>` or a `<meter>` in the content box `r`.
///
/// Without the native look (`appearance: none`, or an author's border or
/// background on a bar), a slider keeps its thumb, and a bar is two plain
/// rectangles.
fn bar(items: &mut Vec<DisplayItem>, control: &ControlContent, style: &ComputedStyle, r: Rect) {
    let rtl = style.direction == Direction::Rtl;
    let (native, disabled) = (control.native, control.disabled);
    match control.kind {
        ControlKind::Range { position } => {
            let accent = if disabled {
                DISABLED_ACCENT
            } else {
                accent(style)
            };
            let size = RANGE_THUMB.min(r.width);
            let start = (r.width - size) * position;
            let x = r.x + if rtl { r.width - size - start } else { start };
            let thumb = Rect::new(x, r.y + (r.height - size) / 2.0, size, size);
            if native {
                let track = Rect::new(r.x, r.y + (r.height - TRACK) / 2.0, r.width, TRACK);
                let (fill, border) = if disabled {
                    (Rgba::rgb(0xFA, 0xFA, 0xFA), DISABLED_BORDER)
                } else {
                    track_colors(accent)
                };
                let radius = TRACK / 2.0;
                items.push(rect(track, fill, radius));
                items.push(filled(track, start + size / 2.0, rtl, accent, radius));
                items.push(ring(track, border, radius));
            }
            items.push(rect(thumb, accent, size / 2.0));
        }
        ControlKind::Progress { done } if native => {
            // Without a value, Chromium moves a bar to and fro; swb shows it
            // at the start.
            let part = done.unwrap_or(0.2);
            let track = half_height(r);
            let radius = track.height.min(track.width) / 2.0;
            let accent = accent(style);
            let (fill, border) = track_colors(accent);
            items.push(rect(track, fill, radius));
            if part > 0.0 {
                items.push(filled(track, track.width * part, rtl, accent, radius));
            }
            items.push(ring(track, border, radius));
        }
        ControlKind::Meter {
            filled: part,
            level,
        } if native => {
            let track = half_height(r);
            let radius = track.height.min(track.width) / 2.0;
            let inner = Rect::new(
                track.x + 1.0,
                track.y + 1.0,
                (track.width - 2.0).max(0.0),
                (track.height - 2.0).max(0.0),
            );
            let color = match level {
                MeterLevel::Optimum => Rgba::rgb(0x10, 0x7C, 0x10),
                MeterLevel::Suboptimal => Rgba::rgb(0xFF, 0xB9, 0x00),
                MeterLevel::Poor => Rgba::rgb(0xD8, 0x3B, 0x01),
            };
            items.push(rect(track, TRACK_FILL, radius));
            if part > 0.0 {
                let radius = (radius - 1.0).max(0.0);
                items.push(filled(inner, inner.width * part, rtl, color, radius));
            }
            items.push(ring(track, METER_BORDER, radius));
        }
        ControlKind::Progress { done } => {
            items.push(rect(r, Rgba::rgb(0x80, 0x80, 0x80), 0.0));
            let width = r.width * done.unwrap_or(0.0);
            items.push(filled(r, width, rtl, Rgba::rgb(0x00, 0x80, 0x00), 0.0));
        }
        ControlKind::Meter {
            filled: part,
            level,
        } => {
            let color = match level {
                MeterLevel::Optimum => Rgba::rgb(0x77, 0xAA, 0x33),
                MeterLevel::Suboptimal => Rgba::rgb(0xDD, 0xBB, 0x33),
                MeterLevel::Poor => Rgba::rgb(0xCC, 0x44, 0x44),
            };
            let track = half_height(r);
            items.push(rect(track, Rgba::rgb(0xCC, 0xCC, 0xCC), 0.0));
            items.push(filled(track, r.width * part, rtl, color, 0.0));
        }
        _ => {}
    }
}

/// The track of a native bar: half as high as its box, in the middle.
fn half_height(r: Rect) -> Rect {
    Rect::new(r.x, r.y + r.height / 4.0, r.width, r.height / 2.0)
}

/// The first `width` px of `track`, whose corners have the radius `radius`.
fn filled(track: Rect, width: f32, rtl: bool, color: Rgba, radius: f32) -> DisplayItem {
    let width = width.clamp(0.0, track.width);
    // The far end is straight until it reaches the round end of the track.
    let far = (width - (track.width - radius)).max(0.0);
    let (near, far) = ((radius, radius), (far, far));
    let x = if rtl { track.right() - width } else { track.x };
    DisplayItem::Rect {
        rect: Rect::new(x, track.y, width, track.height),
        radii: if rtl {
            [far, near, near, far]
        } else {
            [near, far, far, near]
        },
        color,
    }
}

/// The arrow of a select: a chevron centered 9 px from the right edge,
/// scaled with the font size (13.33 px is Chromium's default).
///
/// On macOS (Chrome 159) it is thinner, centered 6 px from the edge and has
/// one size.
fn arrow(items: &mut Vec<DisplayItem>, style: &ComputedStyle, r: Rect) {
    if MAC {
        let (cx, cy) = (r.right() - 6.0, r.y + r.height / 2.0);
        items.push(DisplayItem::Polyline {
            points: Arc::from([
                Point::new(cx - 3.75, cy - 2.0),
                Point::new(cx, cy + 1.75),
                Point::new(cx + 3.75, cy - 2.0),
            ]),
            width: 1.0,
            color: style.color,
        });
        return;
    }
    let k = (style.font_size / 13.333_333).clamp(0.5, 4.0);
    let cx = r.right() - 9.0 * k;
    let cy = r.y + r.height / 2.0;
    items.push(DisplayItem::Polyline {
        points: Arc::from([
            Point::new(cx - 4.0 * k, cy - 2.5 * k),
            Point::new(cx, cy + 2.0 * k),
            Point::new(cx + 4.0 * k, cy - 2.5 * k),
        ]),
        width: 1.5 * k,
        color: style.color,
    });
}

fn rect(r: Rect, color: Rgba, radius: f32) -> DisplayItem {
    DisplayItem::Rect {
        rect: r,
        radii: [(radius, radius); 4],
        color,
    }
}

/// A 1 px border inside `r`.
fn ring(r: Rect, color: Rgba, radius: f32) -> DisplayItem {
    DisplayItem::Border {
        rect: r,
        widths: [1.0; 4],
        colors: [color; 4],
        styles: [BorderStyle::Solid; 4],
        radii: [(radius, radius); 4],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control(kind: ControlKind, checked: bool) -> ControlContent {
        ControlContent {
            kind,
            checked,
            disabled: false,
            native: true,
            caret: None,
            scroll: Point::default(),
        }
    }

    #[test]
    fn checked_checkbox_has_a_check_mark() {
        let style = ComputedStyle::initial();
        let r = Rect::new(0.0, 0.0, 13.0, 13.0);
        let items = native_look(&control(ControlKind::Checkbox, true), &style, r, r);
        assert!(matches!(items[0], DisplayItem::Rect { color, .. } if color == ACCENT));
        assert!(matches!(items[1], DisplayItem::Polyline { color, .. } if color == Rgba::WHITE));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn accent_colors() {
        let mut style = (*ComputedStyle::initial()).clone();
        for (color, on_it, beside_it) in [
            (Rgba::rgb(0xCC, 0, 0), Rgba::WHITE, TRACK_FILL),
            (Rgba::rgb(0x88, 0x88, 0x88), Rgba::WHITE, TRACK_FILL),
            (Rgba::rgb(0x94, 0x94, 0x94), Rgba::WHITE, DARK),
            (Rgba::rgb(0x95, 0x95, 0x95), DARK, DARK),
            (Rgba::rgb(0xFF, 0xFF, 0), DARK, DARK),
        ] {
            style.accent_color = Some(swb_style::Color::Rgba(color));
            assert_eq!(accent(&style), color);
            assert_eq!(contrasting(color, Rgba::WHITE), on_it, "{color:?}");
            assert_eq!(track_colors(color).0, beside_it, "{color:?}");
        }
        style.accent_color = Some(swb_style::Color::Rgba(Rgba::new(0, 0, 255, 77)));
        assert_eq!(accent(&style), Rgba::rgb(178, 178, 255));
    }

    #[test]
    fn styled_select_keeps_its_arrow() {
        // The user-agent style sheet gives a select `appearance: auto`.
        let mut style = (*ComputedStyle::initial()).clone();
        style.appearance = Appearance::Auto;
        let r = Rect::new(0.0, 0.0, 30.0, 19.0);
        let mut select = control(ControlKind::Select, false);
        select.native = false;
        let items = native_look(&select, &style, r, r);
        assert_eq!(items.len(), 1);
        assert!(matches!(items[0], DisplayItem::Polyline { .. }));
    }
}
