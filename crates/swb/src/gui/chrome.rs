//! The browser UI around the page on macOS: the tab strip in the title bar, and
//! the toolbar with the address field below it. It is drawn with the same
//! display list and rasterizer as pages. Other systems have the plain toolbar
//! (`toolbar.rs`; [`super::BROWSER_UI`]).

use std::sync::Arc;

use swb_engine::{ShownText, TextEdit, Url};
use swb_layout::svg::{PathSegment, StrokeStyle, SvgPath};
use swb_layout::{Matrix, Point, Rect};
use swb_paint::{DisplayItem, DisplayList};
use swb_style::{FillRule, Rgba, StrokeLinecap, StrokeLinejoin};
use swb_text::FontContext;

use super::toolbar::{Toolbar, ToolbarHit, ToolbarState, UiLine, rect, shape_line, shown_text};

/// Height of the tab strip in CSS px.
pub(super) const STRIP_HEIGHT: f32 = 40.0;
/// Height of the toolbar below it.
pub(super) const BAR_HEIGHT: f32 = 42.0;

/// The room of the window's buttons at the left of the strip.
const WINDOW_BUTTONS: f32 = 80.0;
const TAB_TOP: f32 = 7.0;
const TAB_MAX: f32 = 232.0;
const TAB_MIN: f32 = 44.0;
/// A tab at least this wide shows its close button also when it is not active.
const TAB_WITH_CLOSE: f32 = 88.0;
const CLOSE_SIZE: f32 = 18.0;
const BUTTON: f32 = 30.0;
pub(super) const TEXT_SIZE: f32 = 13.0;
const FIELD_PADDING: f32 = 14.0;
/// The room of the star at the right end of the address field.
const STAR_ROOM: f32 = 32.0;

/// A tab as the strip shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TabLabel {
    pub(crate) title: String,
    pub(crate) loading: bool,
}

/// What the UI shows besides the address and the state of the page.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Look {
    pub(crate) tabs: Vec<TabLabel>,
    pub(crate) active: usize,
    /// What the pointer is over.
    pub(crate) hover: Option<ToolbarHit>,
    pub(crate) dark: bool,
    /// The window has no buttons at the left (it is fullscreen).
    pub(crate) no_window_buttons: bool,
    /// The page is a bookmark.
    pub(crate) starred: bool,
    /// The browser keeps bookmarks: the star shows.
    pub(crate) bookmarks: bool,
}

/// The colors of the UI.
#[derive(Clone, Copy)]
pub(super) struct Colors {
    strip: Rgba,
    pub(super) bar: Rgba,
    pub(super) line: Rgba,
    pub(super) text: Rgba,
    pub(super) faint: Rgba,
    disabled: Rgba,
    field: Rgba,
    pub(super) hover: Rgba,
    pub(super) selection: Rgba,
    pub(super) accent: Rgba,
}

const LIGHT: Colors = Colors {
    strip: Rgba::rgb(0xDF, 0xE2, 0xE7),
    bar: Rgba::rgb(0xFF, 0xFF, 0xFF),
    line: Rgba::rgb(0xDA, 0xDC, 0xE0),
    text: Rgba::rgb(0x20, 0x21, 0x24),
    faint: Rgba::rgb(0x5F, 0x63, 0x68),
    disabled: Rgba::rgb(0xB8, 0xBC, 0xC2),
    field: Rgba::rgb(0xF0, 0xF2, 0xF5),
    hover: Rgba::rgb(0xE6, 0xE9, 0xED),
    selection: Rgba::rgb(0xB5, 0xD5, 0xFF),
    accent: Rgba::rgb(0x1A, 0x73, 0xE8),
};

const DARK: Colors = Colors {
    strip: Rgba::rgb(0x1D, 0x1E, 0x21),
    bar: Rgba::rgb(0x32, 0x33, 0x37),
    line: Rgba::rgb(0x46, 0x48, 0x4D),
    text: Rgba::rgb(0xEC, 0xED, 0xEF),
    faint: Rgba::rgb(0xA6, 0xAA, 0xB0),
    disabled: Rgba::rgb(0x6B, 0x6E, 0x74),
    field: Rgba::rgb(0x22, 0x23, 0x27),
    hover: Rgba::rgb(0x46, 0x48, 0x4D),
    selection: Rgba::rgb(0x2F, 0x5B, 0x97),
    accent: Rgba::rgb(0x8A, 0xB4, 0xF8),
};

impl Look {
    pub(super) fn colors(&self) -> Colors {
        if self.dark { DARK } else { LIGHT }
    }
}

// ----- Geometry -----

fn strip_start(look: &Look) -> f32 {
    if look.no_window_buttons {
        8.0
    } else {
        WINDOW_BUTTONS
    }
}

/// The width of a tab in a window `width` CSS px wide.
fn tab_width(look: &Look, width: f32) -> f32 {
    let room = width - strip_start(look) - BUTTON - 40.0;
    (room / look.tabs.len().max(1) as f32).clamp(TAB_MIN, TAB_MAX)
}

fn tab_rect(look: &Look, index: usize, width: f32) -> Rect {
    let w = tab_width(look, width);
    Rect::new(
        strip_start(look) + index as f32 * w,
        TAB_TOP,
        w,
        STRIP_HEIGHT - TAB_TOP,
    )
}

fn close_rect(tab: Rect) -> Rect {
    Rect::new(
        tab.right() - CLOSE_SIZE - 8.0,
        tab.y + (tab.height - CLOSE_SIZE) / 2.0,
        CLOSE_SIZE,
        CLOSE_SIZE,
    )
}

fn new_tab_rect(look: &Look, width: f32) -> Rect {
    let x = tab_rect(look, look.tabs.len(), width).x + 4.0;
    Rect::new(x, TAB_TOP + 2.0, 28.0, 28.0)
}

fn button_rect(index: usize) -> Rect {
    Rect::new(
        8.0 + index as f32 * (BUTTON + 2.0),
        STRIP_HEIGHT + (BAR_HEIGHT - BUTTON) / 2.0,
        BUTTON,
        BUTTON,
    )
}

/// The address field in a window `width` CSS px wide.
pub(super) fn field_rect(width: f32) -> Rect {
    let x = button_rect(3).x + 4.0;
    Rect::new(
        x,
        STRIP_HEIGHT + 5.0,
        (width - x - 12.0).max(80.0),
        BAR_HEIGHT - 10.0,
    )
}

fn star_rect(width: f32) -> Rect {
    let field = field_rect(width);
    Rect::new(field.right() - STAR_ROOM, field.y, 28.0, field.height)
}

/// The x position in the address text for a window x position.
pub(super) fn text_x(x: f32, width: f32) -> f32 {
    x - field_rect(width).x - FIELD_PADDING
}

/// The room for the address text in a window `width` CSS px wide.
fn text_room(width: f32) -> f32 {
    field_rect(width).width - FIELD_PADDING - STAR_ROOM - 4.0
}

/// How far a long address moves to the left so that the caret at `caret` stays in
/// the field.
pub(super) fn text_shift(caret: f32, width: f32) -> f32 {
    (caret - text_room(width) + 2.0).max(0.0)
}

/// The caret of the address field `address` while it has the focus.
pub(super) fn address_caret(address: &TextEdit, fonts: &mut FontContext, width: f32) -> Rect {
    let field = field_rect(width);
    let shown = shown_text(address);
    let caret = shape_line(fonts, &shown.text, TEXT_SIZE).x_at(shown.caret);
    Rect::new(
        (field.x + FIELD_PADDING - text_shift(caret, width) + caret).round(),
        field.y + 8.0,
        1.0,
        field.height - 16.0,
    )
}

/// The line under the text that an input method composes in a field whose text
/// starts at `start` (on the baseline).
pub(super) fn push_underline(
    items: &mut Vec<DisplayItem>,
    line: &UiLine,
    shown: &ShownText,
    start: Point,
    colors: &Colors,
) {
    if shown.composed.is_empty() {
        return;
    }
    let x0 = line.x_at(shown.composed.start);
    let x1 = line.x_at(shown.composed.end);
    let under = Rect::new(start.x + x0, (start.y + 3.0).round(), x1 - x0, 1.0);
    items.push(rect(under, colors.text));
}

/// True if tab `index` shows its close button.
fn shows_close(look: &Look, index: usize, width: f32) -> bool {
    let over =
        matches!(look.hover, Some(ToolbarHit::Tab(k) | ToolbarHit::CloseTab(k)) if k == index);
    index == look.active || (over && width >= TAB_WITH_CLOSE)
}

/// What is at (x, y) in the UI.
pub(super) fn hit(look: &Look, x: f32, y: f32, width: f32) -> Option<ToolbarHit> {
    let p = Point::new(x, y);
    if y < STRIP_HEIGHT {
        for index in 0..look.tabs.len() {
            let tab = tab_rect(look, index, width);
            // The tab takes the presses above it too: the edge of the window.
            if x >= tab.x && x < tab.right() {
                let close = close_rect(tab);
                return Some(
                    if close.contains(p) && (index == look.active || tab.width >= TAB_WITH_CLOSE) {
                        ToolbarHit::CloseTab(index)
                    } else {
                        ToolbarHit::Tab(index)
                    },
                );
            }
        }
        return Some(if new_tab_rect(look, width).contains(p) {
            ToolbarHit::NewTab
        } else {
            ToolbarHit::TitleBar
        });
    }
    for (index, hit) in [ToolbarHit::Back, ToolbarHit::Forward, ToolbarHit::Reload]
        .into_iter()
        .enumerate()
    {
        if button_rect(index).contains(p) {
            return Some(hit);
        }
    }
    if star_rect(width).contains(p) {
        return Some(ToolbarHit::Star);
    }
    field_rect(width)
        .contains(p)
        .then(|| ToolbarHit::Address(text_x(x, width)))
}

/// The index that a tab dragged to the window position `x` goes to.
pub(super) fn drop_index(look: &Look, x: f32, width: f32) -> usize {
    let k = (x - strip_start(look)) / tab_width(look, width);
    (k.max(0.0) as usize).min(look.tabs.len().saturating_sub(1))
}

// ----- Drawing -----

/// A rectangle with round corners.
pub(super) fn round(r: Rect, radius: f32, color: Rgba) -> DisplayItem {
    DisplayItem::Rect {
        rect: r,
        radii: [(radius, radius); 4],
        color,
    }
}

/// A line through `points` (relative to the center of `r`), closed or open.
fn path(points: &[(f32, f32)], closed: bool) -> Option<Arc<SvgPath>> {
    let mut segments: Vec<PathSegment> = points
        .iter()
        .enumerate()
        .map(|(k, &(x, y))| {
            let p = Point::new(x, y);
            if k == 0 {
                PathSegment::MoveTo(p)
            } else {
                PathSegment::LineTo(p)
            }
        })
        .collect();
    if closed {
        segments.push(PathSegment::Close);
    }
    SvgPath::from_segments(&segments).map(Arc::new)
}

/// Draws lines through the points, relative to the center of `r`.
pub(super) fn line_icon(
    items: &mut Vec<DisplayItem>,
    r: Rect,
    lines: &[&[(f32, f32)]],
    color: Rgba,
) {
    let center = Matrix::translate(r.x + r.width / 2.0, r.y + r.height / 2.0);
    for points in lines {
        if let Some(path) = path(points, false) {
            items.push(DisplayItem::StrokePath {
                path,
                transform: center,
                paint: color.into(),
                stroke: Arc::new(StrokeStyle {
                    width: 1.6,
                    cap: StrokeLinecap::Round,
                    join: StrokeLinejoin::Round,
                    miter_limit: 4.0,
                    dashes: None,
                    dash_offset: 0.0,
                }),
                anti_alias: true,
            });
        }
    }
}

const BACK: &[&[(f32, f32)]] = &[
    &[(6.0, 0.0), (-6.0, 0.0)],
    &[(-0.5, -5.5), (-6.0, 0.0), (-0.5, 5.5)],
];
const FORWARD: &[&[(f32, f32)]] = &[
    &[(-6.0, 0.0), (6.0, 0.0)],
    &[(0.5, -5.5), (6.0, 0.0), (0.5, 5.5)],
];
pub(super) const CROSS: &[&[(f32, f32)]] =
    &[&[(-3.6, -3.6), (3.6, 3.6)], &[(3.6, -3.6), (-3.6, 3.6)]];
const STOP: &[&[(f32, f32)]] = &[&[(-5.0, -5.0), (5.0, 5.0)], &[(5.0, -5.0), (-5.0, 5.0)]];
const PLUS: &[&[(f32, f32)]] = &[&[(-5.5, 0.0), (5.5, 0.0)], &[(0.0, -5.5), (0.0, 5.5)]];

/// The reload arrow: most of a circle and its head.
fn reload_icon(items: &mut Vec<DisplayItem>, r: Rect, color: Rgba) {
    let radius = 5.8_f32;
    let arc: Vec<(f32, f32)> = (0..=30)
        .map(|k| {
            let angle = (20.0 + k as f32 * 10.0).to_radians();
            (radius * angle.cos(), radius * angle.sin())
        })
        .collect();
    let head = [(5.9, -6.2), (5.9, -2.0), (1.7, -2.0)];
    line_icon(items, r, &[&arc, &head], color);
}

/// The five-pointed star of a bookmark, filled or as a line.
pub(super) fn star_icon(items: &mut Vec<DisplayItem>, r: Rect, filled: bool, color: Rgba) {
    let points: Vec<(f32, f32)> = (0..10)
        .map(|k| {
            let angle = (k as f32).mul_add(36.0, -90.0).to_radians();
            let radius = if k % 2 == 0 { 7.0 } else { 3.1 };
            (radius * angle.cos(), radius * angle.sin())
        })
        .collect();
    if filled {
        if let Some(path) = path(&points, true) {
            items.push(DisplayItem::FillPath {
                path,
                transform: Matrix::translate(r.x + r.width / 2.0, r.y + r.height / 2.0),
                paint: color.into(),
                rule: FillRule::NonZero,
                anti_alias: true,
            });
        }
    } else {
        let mut closed = points;
        closed.extend_from_within(..2);
        line_icon(items, r, &[&closed], color);
    }
}

/// `text` as a line of at most `width` CSS px, with an ellipsis if it is cut.
pub(super) fn fitted_line(fonts: &mut FontContext, text: &str, size: f32, width: f32) -> UiLine {
    // More characters than a line can show cost time to shape.
    let text: String = text.chars().take(400).collect();
    let line = shape_line(fonts, &text, size);
    if line.width <= width {
        return line;
    }
    let room = width - shape_line(fonts, "…", size).width;
    let end = line
        .boundaries
        .iter()
        .take_while(|b| b.1 <= room)
        .last()
        .map_or(0, |b| b.0);
    let cut = format!("{}…", text.get(..end).unwrap_or("").trim_end());
    shape_line(fonts, &cut, size)
}

/// The display list of the UI in a window `width` CSS px wide.
pub(super) fn display_list(
    toolbar: &Toolbar,
    fonts: &mut FontContext,
    width: f32,
    state: &ToolbarState,
) -> DisplayList {
    let look = &toolbar.look;
    let colors = look.colors();
    let mut items = vec![
        rect(Rect::new(0.0, 0.0, width, STRIP_HEIGHT), colors.strip),
        rect(Rect::new(0.0, STRIP_HEIGHT, width, BAR_HEIGHT), colors.bar),
        rect(
            Rect::new(0.0, STRIP_HEIGHT + BAR_HEIGHT - 1.0, width, 1.0),
            colors.line,
        ),
    ];
    for index in 0..look.tabs.len() {
        push_tab(&mut items, fonts, look, index, width);
    }
    let plus = new_tab_rect(look, width);
    if look.hover == Some(ToolbarHit::NewTab) {
        items.push(round(plus, 14.0, colors.hover));
    }
    line_icon(&mut items, plus, PLUS, colors.faint);

    let buttons = [
        (ToolbarHit::Back, state.can_go_back),
        (ToolbarHit::Forward, state.can_go_forward),
        (ToolbarHit::Reload, true),
    ];
    for (index, (button, enabled)) in buttons.into_iter().enumerate() {
        let r = button_rect(index);
        if enabled && look.hover == Some(button) {
            items.push(round(r, BUTTON / 2.0, colors.hover));
        }
        let color = if enabled {
            colors.text
        } else {
            colors.disabled
        };
        match button {
            ToolbarHit::Back => line_icon(&mut items, r, BACK, color),
            ToolbarHit::Forward => line_icon(&mut items, r, FORWARD, color),
            _ if state.loading => line_icon(&mut items, r, STOP, color),
            _ => reload_icon(&mut items, r, color),
        }
    }
    push_field(&mut items, toolbar, fonts, width);
    DisplayList { items }
}

fn push_tab(
    items: &mut Vec<DisplayItem>,
    fonts: &mut FontContext,
    look: &Look,
    index: usize,
    width: f32,
) {
    let Some(tab) = look.tabs.get(index) else {
        return;
    };
    let colors = look.colors();
    let r = tab_rect(look, index, width);
    let active = index == look.active;
    let over =
        matches!(look.hover, Some(ToolbarHit::Tab(k) | ToolbarHit::CloseTab(k)) if k == index);
    if active {
        items.push(DisplayItem::Rect {
            rect: r,
            radii: [(10.0, 10.0), (10.0, 10.0), (0.0, 0.0), (0.0, 0.0)],
            color: colors.bar,
        });
    } else if over {
        let inner = Rect::new(r.x + 2.0, r.y + 1.0, r.width - 4.0, r.height - 6.0);
        items.push(round(inner, 8.0, colors.hover));
    } else if index + 1 != look.active {
        let x = (r.right() - 1.0).round();
        items.push(rect(Rect::new(x, r.y + 8.0, 1.0, 16.0), colors.line));
    }
    let close = close_rect(r);
    let with_close = shows_close(look, index, r.width);
    let right = if with_close {
        close.x - 4.0
    } else {
        r.right() - 10.0
    };
    let mut left = r.x + 12.0;
    if tab.loading && r.width >= TAB_WITH_CLOSE {
        // A ring: the page loads.
        items.push(DisplayItem::Border {
            rect: Rect::new(left, r.y + 11.0, 11.0, 11.0),
            widths: [1.6; 4],
            colors: [colors.accent; 4],
            styles: [swb_style::BorderStyle::Solid; 4],
            radii: [(5.5, 5.5); 4],
        });
        left += 18.0;
    }
    let line = fitted_line(fonts, &tab.title, 12.5, (right - left).max(0.0));
    line.push_items(
        items,
        Point::new(left, r.y + 21.0),
        if active { colors.text } else { colors.faint },
    );
    if with_close {
        if look.hover == Some(ToolbarHit::CloseTab(index)) {
            items.push(round(close, CLOSE_SIZE / 2.0, colors.line));
        }
        line_icon(items, close, CROSS, colors.faint);
    }
}

/// The address without what every address has (`https://` and a lone `/`) and
/// without a user name: `http://bank.example@other.example/` is a page of
/// `other.example`.
pub(super) fn short_address(address: &str) -> String {
    let mut url = Url::parse(address).ok();
    if let Some(url) = &mut url {
        // They fail for URLs that cannot have a user name.
        let _ = url.set_username("");
        let _ = url.set_password(None);
    }
    let address = url.as_ref().map_or(address, Url::as_str);
    let short = address
        .strip_prefix("https://")
        .or_else(|| address.strip_prefix("http://"))
        .unwrap_or(address);
    match short.strip_suffix('/') {
        Some(host) if !host.contains('/') => host.to_owned(),
        _ => short.to_owned(),
    }
}

/// `short` ([`short_address`]) without the first labels of a host that does not
/// fit in `room`: the end of a host says whose page it is.
pub(super) fn with_visible_host(fonts: &mut FontContext, short: String, room: f32) -> String {
    let host = short.split(['/', '?', '#']).next().unwrap_or("");
    // A page may make a host of megabytes. DNS allows 253 characters.
    let last = host.floor_char_boundary(host.len().saturating_sub(253));
    let label = host.get(last..).and_then(|rest| rest.find('.'));
    let mut cut = if last == 0 {
        0
    } else {
        label.map_or(last, |dot| last + dot + 1)
    };
    while cut < host.len() {
        let start = if cut == 0 { "" } else { "\u{2026}." };
        let shown = format!("{start}{}", host.get(cut..).unwrap_or(""));
        if shape_line(fonts, &shown, TEXT_SIZE).width <= room {
            break;
        }
        match host.get(cut..).and_then(|rest| rest.find('.')) {
            Some(dot) => cut += dot + 1,
            None => break,
        }
    }
    if cut == 0 {
        return short;
    }
    format!("\u{2026}.{}", short.get(cut..).unwrap_or(""))
}

fn push_field(
    items: &mut Vec<DisplayItem>,
    toolbar: &Toolbar,
    fonts: &mut FontContext,
    width: f32,
) {
    let look = &toolbar.look;
    let colors = look.colors();
    let field = field_rect(width);
    let radius = field.height / 2.0;
    items.push(round(
        field,
        radius,
        if toolbar.focused {
            colors.bar
        } else {
            colors.field
        },
    ));
    if toolbar.focused {
        items.push(DisplayItem::Border {
            rect: field,
            widths: [2.0; 4],
            colors: [colors.accent; 4],
            styles: [swb_style::BorderStyle::Solid; 4],
            radii: [(radius, radius); 4],
        });
    }
    let address = toolbar.address.text();
    let mut x = field.x + FIELD_PADDING;
    let baseline = field.y + field.height / 2.0 + 4.5;
    let room = text_room(width);
    items.push(DisplayItem::PushClip(Rect::new(
        x - 1.0,
        field.y,
        room + 2.0,
        field.height,
    )));
    if toolbar.focused {
        let shown = shown_text(&toolbar.address);
        let line = shape_line(fonts, &shown.text, TEXT_SIZE);
        let start = x - text_shift(line.x_at(shown.caret), width);
        let selection = toolbar.address.selection();
        let composing = !shown.composed.is_empty();
        if !selection.is_empty() && !composing {
            let (x0, x1) = (line.x_at(selection.start), line.x_at(selection.end));
            items.push(rect(
                Rect::new(start + x0, field.y + 7.0, x1 - x0, field.height - 14.0),
                colors.selection,
            ));
        }
        line.push_items(items, Point::new(start, baseline), colors.text);
        push_underline(items, &line, &shown, Point::new(start, baseline), &colors);
        if selection.is_empty() || composing {
            let caret = address_caret(&toolbar.address, fonts, width);
            items.push(rect(caret, colors.text));
        }
        if shown.text.is_empty() {
            shape_line(fonts, "Search or type an address", TEXT_SIZE).push_items(
                items,
                Point::new(x + 2.0, baseline),
                colors.faint,
            );
        }
    } else {
        if is_insecure(address) {
            let note = shape_line(fonts, "Not secure", TEXT_SIZE);
            note.push_items(items, Point::new(x, baseline), colors.faint);
            x += note.width + 9.0;
            items.push(rect(
                Rect::new(x.round(), field.y + 9.0, 1.0, field.height - 18.0),
                colors.line,
            ));
            x += 10.0;
        }
        let room = field.x + FIELD_PADDING + room - x;
        let shown = if address.is_empty() {
            "Search or type an address".to_owned()
        } else {
            with_visible_host(fonts, short_address(address), room)
        };
        let color = if address.is_empty() {
            colors.faint
        } else {
            colors.text
        };
        fitted_line(fonts, &shown, TEXT_SIZE, room).push_items(
            items,
            Point::new(x, baseline),
            color,
        );
    }
    items.push(DisplayItem::PopClip);
    if !address.is_empty() && look.bookmarks {
        push_star(items, look, width);
    }
}

/// The star that bookmarks the page.
fn push_star(items: &mut Vec<DisplayItem>, look: &Look, width: f32) {
    let colors = look.colors();
    let star = star_rect(width);
    if look.hover == Some(ToolbarHit::Star) {
        let r = Rect::new(star.x + 1.0, star.y + 3.0, 26.0, 26.0);
        items.push(round(r, 13.0, colors.hover));
    }
    let color = if look.starred {
        colors.accent
    } else {
        colors.faint
    };
    star_icon(items, star, look.starred, color);
}

/// True for a page that came over a connection without encryption from another
/// machine.
fn is_insecure(address: &str) -> bool {
    Url::parse(address).is_ok_and(|url| {
        let host = url.host_str().unwrap_or("");
        let own = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
        url.scheme() == "http" && !own && !host.ends_with(".localhost")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(tabs: usize) -> Look {
        Look {
            tabs: vec![TabLabel::default(); tabs],
            active: 0,
            ..Look::default()
        }
    }

    #[test]
    fn every_part_of_the_ui_answers_at_its_center() {
        let look = look(3);
        let at = |r: Rect| hit(&look, r.x + r.width / 2.0, r.y + r.height / 2.0, 1000.0);
        assert_eq!(at(tab_rect(&look, 1, 1000.0)), Some(ToolbarHit::Tab(1)));
        assert_eq!(
            at(close_rect(tab_rect(&look, 2, 1000.0))),
            Some(ToolbarHit::CloseTab(2))
        );
        assert_eq!(at(new_tab_rect(&look, 1000.0)), Some(ToolbarHit::NewTab));
        assert_eq!(at(button_rect(2)), Some(ToolbarHit::Reload));
        assert_eq!(at(star_rect(1000.0)), Some(ToolbarHit::Star));
        assert!(matches!(
            at(field_rect(1000.0)),
            Some(ToolbarHit::Address(_))
        ));
        assert_eq!(hit(&look, 990.0, 10.0, 1000.0), Some(ToolbarHit::TitleBar));
        assert_eq!(hit(&look, 40.0, 20.0, 1000.0), Some(ToolbarHit::TitleBar));
    }

    /// Many tabs get narrow, and a narrow one that is not active has no close
    /// button: a press there selects it.
    #[test]
    fn many_tabs_stay_in_the_window() {
        let look = look(18);
        let last = tab_rect(&look, 17, 1000.0);
        assert!(last.right() < 1000.0);
        let close = close_rect(last);
        let (x, y) = (close.x + 4.0, close.y + 4.0);
        assert_eq!(hit(&look, x, y, 1000.0), Some(ToolbarHit::Tab(17)));
        assert_eq!(drop_index(&look, 5000.0, 1000.0), 17);
        assert_eq!(drop_index(&look, 0.0, 1000.0), 0);
    }

    #[test]
    fn the_address_is_short_when_it_is_not_edited() {
        assert_eq!(short_address("https://example.com/"), "example.com");
        assert_eq!(short_address("https://example.com/a/"), "example.com/a/");
        assert_eq!(short_address("about:blank"), "about:blank");
        assert!(is_insecure("http://example.com:80/"));
        assert!(!is_insecure("http://localhost:3000/"));
        assert!(!is_insecure("https://example.com/"));
        assert!(!is_insecure("http://[::1]:3000/") && !is_insecure("http://a.localhost/"));
    }

    #[test]
    fn composed_text_shows_in_the_address_field() {
        let mut fonts = FontContext::for_tests();
        let mut toolbar = Toolbar {
            focused: true,
            look: look(1),
            ..Toolbar::default()
        };
        toolbar.address.set_text("ab");
        toolbar.address.move_to(1, false);
        let before = toolbar.caret_area(&mut fonts, 900.0, false).unwrap();
        toolbar.address.set_composed("ni");
        let after = toolbar.caret_area(&mut fonts, 900.0, false).unwrap();
        assert!(after.x > before.x, "{after:?} after {before:?}");
        assert!(field_rect(900.0).x < before.x && after.bottom() < STRIP_HEIGHT + BAR_HEIGHT);

        let shown = shown_text(&toolbar.address);
        assert_eq!(
            (shown.text.as_str(), shown.composed.clone()),
            ("anib", 1..3)
        );
        let line = shape_line(&mut fonts, &shown.text, TEXT_SIZE);
        let mut items = Vec::new();
        let start = Point::new(10.0, 20.0);
        push_underline(&mut items, &line, &shown, start, &toolbar.look.colors());
        let [DisplayItem::Rect { rect, .. }] = items.as_slice() else {
            panic!("no underline: {items:?}");
        };
        assert_eq!(rect.x, 10.0 + line.x_at(1));
        assert_eq!(rect.right(), 10.0 + line.x_at(3));
        assert_eq!(rect.y, 23.0);

        // The text gets the result only.
        assert_eq!(toolbar.address.text(), "ab");
        // The composition ends when the focus leaves; the text stays.
        assert!(!toolbar.finish_composition(true));
        toolbar.blur();
        assert!(toolbar.finish_composition(true));
        assert_eq!(toolbar.address.shown_composition(), None);
        assert_eq!(toolbar.address.text(), "anib");
        assert!(!toolbar.finish_composition(false));
    }

    #[test]
    fn a_user_name_does_not_look_like_the_host() {
        for trick in [
            "http://localhost:80@evil.test/",
            "http://localhost@evil.test/",
        ] {
            assert!(is_insecure(trick), "{trick}");
            assert_eq!(short_address(trick), "evil.test");
        }
        assert_eq!(
            short_address("https://bank.test:x@evil.test/a"),
            "evil.test/a"
        );
    }

    #[test]
    fn the_end_of_a_long_host_stays_visible() {
        let mut fonts = FontContext::for_tests();
        let long = format!("www.bank.test.{}evil.test/login", "a.".repeat(80));
        let shown = with_visible_host(&mut fonts, long, 200.0);
        assert!(shown.starts_with("\u{2026}.") && shown.ends_with("evil.test/login"));
        assert!(shown.len() < 80, "{shown}");
        let endless = format!("{}evil.test/", "a.".repeat(1_000_000));
        let shown = with_visible_host(&mut fonts, endless, 200.0);
        assert!(shown.ends_with("evil.test/") && shown.len() < 80, "{shown}");
        let short = with_visible_host(&mut fonts, "a.test/b".to_owned(), 200.0);
        assert_eq!(short, "a.test/b");
    }

    #[test]
    fn a_long_title_is_cut_with_an_ellipsis() {
        let mut fonts = FontContext::for_tests();
        let line = fitted_line(&mut fonts, &"wide ".repeat(40), 12.0, 100.0);
        assert!(line.width <= 100.0 && line.width > 60.0, "{}", line.width);
        let short = fitted_line(&mut fonts, "a", 12.0, 100.0);
        assert_eq!(short.boundaries.len(), 2);
    }
}
