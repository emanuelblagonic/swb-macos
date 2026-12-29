//! The browser toolbar (back, forward, reload, the JavaScript toggle,
//! address bar) and the status bubble, drawn with the same display list
//! and rasterizer as pages.

use std::sync::Arc;

use swb_engine::{ShownText, TextEdit};
use swb_layout::{Point, PositionedGlyph, Rect};
use swb_paint::{DisplayItem, DisplayList};
use swb_style::{BorderStyle, Rgba};
use swb_text::{
    FamilyName, FontContext, FontId, FontQuery, FontStyle, GenericFamily, ShapeOptions,
};

use super::downloads::DownloadList;
use super::find::FindBar;
use super::suggest::Suggestions;
use super::{BROWSER_UI, chrome};

/// Height of the toolbar in CSS px; with the browser UI of macOS, with the tabs.
pub(crate) const TOOLBAR_HEIGHT: f32 = if BROWSER_UI {
    chrome::STRIP_HEIGHT + chrome::BAR_HEIGHT
} else {
    40.0
};
const BUTTON: f32 = 28.0;
const UI_FONT_SIZE: f32 = 14.0;
const FIELD_PADDING: f32 = 10.0;

const BACKGROUND: Rgba = Rgba::rgb(0xEC, 0xEC, 0xEC);
const BORDER: Rgba = Rgba::rgb(0xC8, 0xC8, 0xC8);
const ICON: Rgba = Rgba::rgb(0x30, 0x30, 0x30);
const ICON_DISABLED: Rgba = Rgba::rgb(0xA8, 0xA8, 0xA8);
const SELECTION: Rgba = Rgba::rgb(0xB5, 0xD5, 0xFF);

/// A clickable part of the toolbar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ToolbarHit {
    Back,
    Forward,
    Reload,
    /// The JavaScript toggle.
    JavaScript,
    /// The zoom button at the right end of the address field (shown when
    /// the zoom is not 100 %): it resets the zoom.
    Zoom,
    /// The address field; the value is the x position inside the text.
    Address(f32),
    /// The tab with this index.
    Tab(usize),
    /// The close button of the tab with this index.
    CloseTab(usize),
    NewTab,
    /// The empty part of the title bar.
    TitleBar,
    /// The bookmark star.
    Star,
}

/// State that the toolbar shows, besides the address field.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToolbarState {
    pub(crate) can_go_back: bool,
    pub(crate) can_go_forward: bool,
    pub(crate) loading: bool,
    /// The JavaScript setting.
    pub(crate) javascript: bool,
    /// False if the stack limit of the process rules JavaScript out
    /// (the toggle is dimmed and does nothing).
    pub(crate) javascript_allowed: bool,
    /// The zoom of the page in whole percent when it is not 100 %: the
    /// field shows a button with it ("110%").
    pub(crate) zoom_percent: Option<u32>,
}

/// The zoom in whole percent for the button, `None` at 100 % (ADR 0063
/// section 6): 1/3 gives 33, 2/3 gives 67.
pub(crate) fn zoom_percent(zoom: f64) -> Option<u32> {
    let percent = (zoom * 100.0).round();
    (percent != 100.0 && percent.is_finite() && percent > 0.0).then_some(percent as u32)
}

/// The width of the zoom button in CSS px (room for "500%").
const ZOOM_BUTTON_WIDTH: f32 = 46.0;

/// The gap between the zoom button and the field's edge.
const ZOOM_BUTTON_GAP: f32 = 4.0;

/// One device px in CSS px at the desktop scale `scale`, at least 1 CSS px:
/// the thickness of the toolbar's lines, so that below scale 1 they are
/// whole device pixels and not blurred (ADR 0063 section 6).
fn thin_line(scale: f32) -> f32 {
    if scale > 0.0 && scale < 1.0 {
        1.0 / scale
    } else {
        1.0
    }
}

/// The toolbar: address field state and geometry.
#[derive(Default)]
pub(crate) struct Toolbar {
    pub(crate) address: TextEdit,
    pub(crate) focused: bool,
    /// The open find bar (macOS).
    pub(super) find: Option<FindBar>,
    /// The list under the address field, while the field has the focus.
    pub(super) suggestions: Option<Suggestions>,
    /// The list of the downloads if it is open.
    pub(super) downloads: Option<DownloadList>,
    /// The rest of the browser UI of macOS.
    pub(crate) look: chrome::Look,
}

/// What the focused field `field` of the browser shows: its text with the text
/// that an input method composes.
pub(super) fn shown_text(field: &TextEdit) -> ShownText {
    field.shown_composition().unwrap_or_else(|| ShownText {
        text: field.text().to_owned(),
        composed: 0..0,
        caret: field.cursor(),
    })
}

fn button_rect(index: usize) -> Rect {
    Rect::new(
        6.0 + index as f32 * (BUTTON + 4.0),
        (TOOLBAR_HEIGHT - BUTTON) / 2.0,
        BUTTON,
        BUTTON,
    )
}

/// The least width of the field's text beside the zoom button, in CSS px;
/// a narrower field hides the button.
const MIN_TEXT_WIDTH: f32 = 120.0;

/// True if the zoom button shows: the zoom is not 100 % and the field is
/// wide enough for the button and some text.
pub(crate) fn zoom_button_shown(width: f32, zoom: f64) -> bool {
    zoom_percent(zoom).is_some() && zoom_button_fits(width)
}

/// True if the field of a window `width` CSS px wide has room for the
/// button and some text.
fn zoom_button_fits(width: f32) -> bool {
    field_rect(width).width >= ZOOM_BUTTON_WIDTH + ZOOM_BUTTON_GAP + FIELD_PADDING + MIN_TEXT_WIDTH
}

/// The clip of the field's text: the field without the zoom button.
fn text_clip(width: f32, button: bool) -> Rect {
    let field = field_rect(width);
    let room = if button {
        ZOOM_BUTTON_WIDTH + ZOOM_BUTTON_GAP
    } else {
        0.0
    };
    Rect::new(
        field.x + FIELD_PADDING / 2.0,
        field.y,
        (field.width - FIELD_PADDING - room).max(0.0),
        field.height,
    )
}

/// The zoom button inside the field's right end.
fn zoom_rect(width: f32) -> Rect {
    let field = field_rect(width);
    Rect::new(
        field.right() - ZOOM_BUTTON_GAP - ZOOM_BUTTON_WIDTH,
        field.y + 3.0,
        ZOOM_BUTTON_WIDTH,
        field.height - 6.0,
    )
}

fn field_rect(width: f32) -> Rect {
    let x = button_rect(4).x + 4.0;
    Rect::new(x, 5.0, (width - x - 8.0).max(40.0), TOOLBAR_HEIGHT - 10.0)
}

impl Toolbar {
    /// The field of the browser that has the keyboard focus.
    pub(crate) fn field(&mut self) -> Option<&mut TextEdit> {
        if self.focused {
            return Some(&mut self.address);
        }
        let find = self.find.as_mut().filter(|find| find.focused);
        find.map(|find| &mut find.text)
    }

    /// True if the find bar has the keyboard focus.
    pub(crate) fn find_focused(&self) -> bool {
        !self.focused && self.find.as_ref().is_some_and(|find| find.focused)
    }

    /// True if a field of the browser has the keyboard focus, not the page.
    pub(crate) fn has_focus(&self) -> bool {
        self.focused || self.find_focused()
    }

    /// The focus goes to the page.
    pub(crate) fn blur(&mut self) {
        self.focused = false;
        if let Some(find) = &mut self.find {
            find.focused = false;
        }
    }

    /// Ends the composition of an input method in the fields of the browser: the
    /// composed text stays. With `lost` only in a field without the focus.
    /// Returns true if there was one.
    pub(super) fn finish_composition(&mut self, lost: bool) -> bool {
        let in_address = !(lost && self.focused) && self.address.keep_composed();
        let find_focused = self.find_focused();
        let find = self.find.as_mut().filter(|_| !(lost && find_focused));
        find.is_some_and(|find| find.text.keep_composed()) || in_address
    }

    /// The caret of the focused field of the browser in CSS px of the window,
    /// for the window of an input method; `button` is true while the zoom
    /// button shows.
    pub(super) fn caret_area(
        &self,
        fonts: &mut FontContext,
        width: f32,
        button: bool,
    ) -> Option<Rect> {
        if self.focused && BROWSER_UI {
            return Some(chrome::address_caret(&self.address, fonts, width));
        }
        if self.focused {
            return Some(self.address_caret(fonts, width, button));
        }
        let find = self.find.as_ref().filter(|find| find.focused)?;
        Some(find.caret(fonts, width))
    }

    /// What is at (x, y), in CSS px of the window; `zoom_button` is true
    /// while the zoom button shows.
    pub(crate) fn hit(&self, x: f32, y: f32, width: f32, zoom_button: bool) -> Option<ToolbarHit> {
        if BROWSER_UI {
            return chrome::hit(&self.look, x, y, width);
        }
        let p = Point::new(x, y);
        if button_rect(0).contains(p) {
            return Some(ToolbarHit::Back);
        }
        if button_rect(1).contains(p) {
            return Some(ToolbarHit::Forward);
        }
        if button_rect(2).contains(p) {
            return Some(ToolbarHit::Reload);
        }
        if button_rect(3).contains(p) {
            return Some(ToolbarHit::JavaScript);
        }
        if zoom_button && zoom_rect(width).contains(p) {
            return Some(ToolbarHit::Zoom);
        }
        field_rect(width)
            .contains(p)
            .then_some(ToolbarHit::Address(Self::text_x(x, width)))
    }

    /// The x position relative to the start of the address text, for a
    /// window x position `x` (CSS px), also outside the field.
    pub(crate) fn text_x(x: f32, width: f32) -> f32 {
        if BROWSER_UI {
            return chrome::text_x(x, width);
        }
        x - field_rect(width).x - FIELD_PADDING
    }

    /// How far the focused field's text is scrolled left so that the caret
    /// stays inside the visible part (left of the zoom button).
    fn text_scroll(&self, line: &UiLine, width: f32, button: bool) -> f32 {
        if !self.focused {
            return 0.0;
        }
        let visible = text_clip(width, button).width - FIELD_PADDING / 2.0 - FIELD_PADDING;
        (line.x_at(self.address.cursor()) + 2.0 - visible).max(0.0)
    }

    /// The caret of the address field in CSS px of the window; `button` is true
    /// while the zoom button shows.
    fn address_caret(&self, fonts: &mut FontContext, width: f32, button: bool) -> Rect {
        let field = field_rect(width);
        let line = shape_line(fonts, self.address.text(), UI_FONT_SIZE);
        let x = field.x + FIELD_PADDING + line.x_at(self.address.cursor())
            - self.text_scroll(&line, width, button);
        Rect::new(x.round(), field.y + 7.0, 1.0, field.height - 14.0)
    }

    /// Moves the cursor of the address field to the character nearest to
    /// `x` (relative to the start of the visible text), in a window `width` CSS
    /// px wide; `button` is true while the zoom button shows.
    pub(crate) fn place_cursor(
        &mut self,
        fonts: &mut FontContext,
        x: f32,
        select: bool,
        width: f32,
        button: bool,
    ) {
        let (line, x) = if BROWSER_UI {
            let line = shape_line(fonts, self.address.text(), chrome::TEXT_SIZE);
            let shift = chrome::text_shift(line.x_at(self.address.cursor()), width);
            (line, x + shift)
        } else {
            let line = shape_line(fonts, self.address.text(), UI_FONT_SIZE);
            let shift = self.text_scroll(&line, width, button);
            (line, x + shift)
        };
        self.address.move_to(line.offset_at(x), select);
    }

    /// Builds the display list of the toolbar at the desktop scale `scale`
    /// (it sets the thickness of the lines).
    pub(crate) fn display_list(
        &self,
        fonts: &mut FontContext,
        width: f32,
        scale: f32,
        state: &ToolbarState,
    ) -> DisplayList {
        if BROWSER_UI {
            return chrome::display_list(self, fonts, width, state);
        }
        let line_width = thin_line(scale);
        let mut items = Vec::new();
        items.push(rect(Rect::new(0.0, 0.0, width, TOOLBAR_HEIGHT), BACKGROUND));
        items.push(rect(
            Rect::new(0.0, TOOLBAR_HEIGHT - line_width, width, line_width),
            BORDER,
        ));

        // While loading, the reload button stops loading.
        let icons = [
            ("\u{2190}", state.can_go_back),
            ("\u{2192}", state.can_go_forward),
            (
                if state.loading {
                    "\u{00D7}"
                } else {
                    "\u{21BB}"
                },
                true,
            ),
        ];
        for (i, (icon, enabled)) in icons.iter().enumerate() {
            let r = button_rect(i);
            let line = shape_line(fonts, icon, 18.0);
            let origin = Point::new(
                r.x + (r.width - line.width) / 2.0,
                r.y + r.height / 2.0 + 6.0,
            );
            line.push_items(
                &mut items,
                origin,
                if *enabled { ICON } else { ICON_DISABLED },
            );
        }

        javascript_toggle(&mut items, fonts, state);

        let field = field_rect(width);
        items.push(DisplayItem::Rect {
            rect: field,
            radii: [(field.height / 2.0, field.height / 2.0); 4],
            color: Rgba::WHITE,
        });
        items.push(DisplayItem::Border {
            rect: field,
            widths: [line_width; 4],
            colors: [if self.focused {
                Rgba::rgb(0x1A, 0x73, 0xE8)
            } else {
                BORDER
            }; 4],
            styles: [BorderStyle::Solid; 4],
            radii: [(field.height / 2.0, field.height / 2.0); 4],
        });
        // The zoom button takes the right end of the field.
        let button = state.zoom_percent.filter(|_| zoom_button_fits(width));
        items.push(DisplayItem::PushClip(text_clip(width, button.is_some())));
        let line = shape_line(fonts, self.address.text(), UI_FONT_SIZE);
        let text_x = field.x + FIELD_PADDING - self.text_scroll(&line, width, button.is_some());
        let baseline = field.y + field.height / 2.0 + 5.0;
        if self.focused {
            let sel = self.address.selection();
            if !sel.is_empty() {
                let x0 = line.x_at(sel.start);
                let x1 = line.x_at(sel.end);
                items.push(rect(
                    Rect::new(text_x + x0, field.y + 6.0, x1 - x0, field.height - 12.0),
                    SELECTION,
                ));
            }
        }
        line.push_items(
            &mut items,
            Point::new(text_x, baseline),
            Rgba::rgb(0x20, 0x20, 0x20),
        );
        if self.focused && self.address.selection().is_empty() {
            let x = text_x + line.x_at(self.address.cursor());
            items.push(rect(
                Rect::new(x.round(), field.y + 7.0, line_width, field.height - 14.0),
                ICON,
            ));
        }
        items.push(DisplayItem::PopClip);
        if let Some(percent) = button {
            zoom_button(&mut items, fonts, width, percent);
        }

        DisplayList { items }
    }

    /// Builds the display list of the status bubble (the URL of the hovered
    /// link) for a window of `width` x `height` CSS px, and the bubble's
    /// rectangle in CSS px. It is drawn after the toolbar, over the page.
    pub(crate) fn status_list(
        fonts: &mut FontContext,
        status: &str,
        width: f32,
        height: f32,
        scale: f32,
    ) -> (DisplayList, Rect) {
        let mut items = Vec::new();
        let bubble = status_bubble(&mut items, fonts, status, width, height, thin_line(scale));
        (DisplayList { items }, bubble)
    }

    /// Builds the display list of a notice ("Press Esc to exit full screen",
    /// "Press Esc to show your cursor") for a window `width` CSS px wide, and
    /// its rectangle in CSS px: a dark pill with white text, centered, with
    /// its top at `top`. The browser draws it over the page (a page cannot
    /// cover or move it).
    pub(crate) fn notice_list(
        fonts: &mut FontContext,
        notice: Notice,
        width: f32,
        top: f32,
    ) -> (DisplayList, Rect) {
        let mut items = Vec::new();
        let line = shape_line(fonts, notice.text(), 14.0);
        let w = (line.width + 32.0).min(width);
        let r = Rect::new(((width - w) / 2.0).max(0.0), top, w, 32.0);
        items.push(DisplayItem::Rect {
            rect: r,
            radii: [(8.0, 8.0); 4],
            color: Rgba::rgb(0x20, 0x21, 0x24),
        });
        items.push(DisplayItem::PushClip(r));
        line.push_items(
            &mut items,
            Point::new(r.x + (r.width - line.width) / 2.0, r.y + 21.0),
            Rgba::WHITE,
        );
        items.push(DisplayItem::PopClip);
        (DisplayList { items }, r)
    }
}

/// A notice that the browser draws over the page for a few seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Notice {
    /// A document entered fullscreen.
    Fullscreen,
    /// The page locked the pointer.
    PointerLock,
}

impl Notice {
    /// The text of the notice.
    pub(crate) fn text(self) -> &'static str {
        match self {
            Notice::Fullscreen => "Press Esc to exit full screen",
            Notice::PointerLock => "Press Esc to show your cursor",
        }
    }
}

/// The JavaScript toggle: "JS" on a blue pill when JavaScript is on, gray
/// text when it is off, light gray text when it is not available.
fn javascript_toggle(items: &mut Vec<DisplayItem>, fonts: &mut FontContext, state: &ToolbarState) {
    let r = button_rect(3);
    let color = if state.javascript && state.javascript_allowed {
        let radius = r.height / 2.0;
        items.push(DisplayItem::Rect {
            rect: r,
            radii: [(radius, radius); 4],
            color: Rgba::rgb(0x1A, 0x73, 0xE8),
        });
        Rgba::WHITE
    } else if state.javascript_allowed {
        ICON
    } else {
        ICON_DISABLED
    };
    let line = shape_line(fonts, "JS", 13.0);
    let origin = Point::new(
        r.x + (r.width - line.width) / 2.0,
        r.y + r.height / 2.0 + 4.5,
    );
    line.push_items(items, origin, color);
}

/// The zoom button: the zoom in whole percent on a light pill at the right
/// end of the address field.
fn zoom_button(items: &mut Vec<DisplayItem>, fonts: &mut FontContext, width: f32, percent: u32) {
    let r = zoom_rect(width);
    let radius = r.height / 2.0;
    items.push(DisplayItem::Rect {
        rect: r,
        radii: [(radius, radius); 4],
        color: Rgba::rgb(0xE6, 0xE6, 0xE6),
    });
    let line = shape_line(fonts, &format!("{percent}%"), 12.0);
    let origin = Point::new(
        r.x + (r.width - line.width) / 2.0,
        r.y + r.height / 2.0 + 4.0,
    );
    line.push_items(items, origin, Rgba::rgb(0x20, 0x20, 0x20));
}

/// The status bubble at the bottom left (the URL of the hovered link); its
/// top edge is `line_width` thick.
fn status_bubble(
    items: &mut Vec<DisplayItem>,
    fonts: &mut FontContext,
    status: &str,
    width: f32,
    height: f32,
    line_width: f32,
) -> Rect {
    // Long URLs (for example `data:` links) are cut; the bubble shows at
    // most 60% of the window width anyway.
    const MAX_CHARS: usize = 300;
    let shown: String = if status.chars().count() > MAX_CHARS {
        status
            .chars()
            .take(MAX_CHARS)
            .chain(std::iter::once('…'))
            .collect()
    } else {
        status.to_owned()
    };
    let line = shape_line(fonts, &shown, 12.0);
    let w = (line.width + 12.0).min(width * 0.6);
    let r = Rect::new(0.0, height - 22.0, w, 22.0);
    items.push(rect(r, Rgba::rgb(0xF4, 0xF4, 0xF4)));
    items.push(DisplayItem::Border {
        rect: r,
        widths: [line_width, line_width, 0.0, 0.0],
        colors: [BORDER; 4],
        styles: [BorderStyle::Solid; 4],
        radii: [(0.0, 0.0); 4],
    });
    items.push(DisplayItem::PushClip(r));
    line.push_items(
        items,
        Point::new(6.0, height - 7.0),
        Rgba::rgb(0x30, 0x30, 0x30),
    );
    items.push(DisplayItem::PopClip);
    r
}

pub(super) fn rect(rect: Rect, color: Rgba) -> DisplayItem {
    DisplayItem::Rect {
        rect,
        radii: [(0.0, 0.0); 4],
        color,
    }
}

/// A shaped line of UI text.
pub(super) struct UiLine {
    runs: Vec<(FontId, f32, Arc<[PositionedGlyph]>)>,
    size: f32,
    pub(super) width: f32,
    /// (byte offset, x) for every character boundary, including the end.
    pub(super) boundaries: Vec<(usize, f32)>,
}

impl UiLine {
    /// The offset of the character boundary nearest to `x`.
    pub(super) fn offset_at(&self, x: f32) -> usize {
        self.boundaries
            .iter()
            .min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs()))
            .map_or(0, |b| b.0)
    }

    pub(super) fn x_at(&self, offset: usize) -> f32 {
        self.boundaries
            .iter()
            .find(|b| b.0 >= offset)
            .map_or(self.width, |b| b.1)
    }

    pub(super) fn push_items(&self, items: &mut Vec<DisplayItem>, origin: Point, color: Rgba) {
        for (font, x, glyphs) in &self.runs {
            items.push(DisplayItem::Text {
                origin: Point::new(origin.x + x, origin.y),
                font: *font,
                size: self.size,
                glyphs: Arc::clone(glyphs),
                color,
                smoothing: swb_text::Smoothing::for_color(color.r, color.g, color.b),
            });
        }
    }
}

pub(super) fn shape_line(fonts: &mut FontContext, text: &str, size: f32) -> UiLine {
    let families = [FamilyName::Generic(if BROWSER_UI {
        GenericFamily::SystemUi
    } else {
        GenericFamily::SansSerif
    })];
    let query = FontQuery {
        families: &families,
        weight: 400.0,
        style: FontStyle::Normal,
        stretch: 100.0,
        variations: &[],
        size: Some(size),
        language: None,
    };
    let options = ShapeOptions::default();
    let mut runs = Vec::new();
    let mut cluster_x: Vec<(usize, f32)> = Vec::new();
    let mut pen = 0.0;
    for run in fonts.itemize(text, &query) {
        let shaped = fonts.shape(run.font, size, &text[run.range.clone()], &options);
        let start = pen;
        let mut glyphs = Vec::with_capacity(shaped.glyphs.len());
        for g in &shaped.glyphs {
            cluster_x.push((run.range.start + g.cluster as usize, pen));
            glyphs.push(PositionedGlyph {
                id: g.glyph,
                x: pen - start + g.x_offset,
                y: -g.y_offset,
            });
            pen += g.x_advance;
        }
        runs.push((run.font, start, Arc::from(glyphs)));
    }
    cluster_x.sort_by_key(|c| c.0);
    cluster_x.dedup_by_key(|c| c.0);
    // One forward pass: both lists are sorted by byte offset.
    let mut next_cluster = 0;
    let mut x = 0.0;
    let mut boundaries: Vec<(usize, f32)> = text
        .char_indices()
        .map(|(i, _)| {
            while let Some(&(offset, cluster_start)) = cluster_x.get(next_cluster)
                && offset <= i
            {
                x = cluster_start;
                next_cluster += 1;
            }
            (i, x)
        })
        .collect();
    boundaries.push((text.len(), pen));
    UiLine {
        runs,
        size,
        width: pen,
        boundaries,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_shows_the_zoom_in_whole_percent() {
        assert_eq!(zoom_percent(1.0), None);
        assert_eq!(zoom_percent(1.1), Some(110));
        assert_eq!(zoom_percent(1.0 / 3.0), Some(33));
        assert_eq!(zoom_percent(2.0 / 3.0), Some(67));
        assert_eq!(zoom_percent(0.25), Some(25));
        assert_eq!(zoom_percent(5.0), Some(500));
        // A zoom that rounds to 100 % shows no button.
        assert_eq!(zoom_percent(1.004), None);
        assert_eq!(zoom_percent(f64::NAN), None);
    }

    // The browser UI of macOS has no zoom button.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_zoom_button_is_hit_only_while_it_shows() {
        let width = 800.0;
        let button = zoom_rect(width);
        let at = Point::new(
            button.x + button.width / 2.0,
            button.y + button.height / 2.0,
        );
        assert_eq!(
            Toolbar::default().hit(at.x, at.y, width, true),
            Some(ToolbarHit::Zoom)
        );
        assert!(matches!(
            Toolbar::default().hit(at.x, at.y, width, false),
            Some(ToolbarHit::Address(_))
        ));
        // The button is inside the field.
        assert!(field_rect(width).contains(at));
    }

    #[test]
    fn the_lines_are_whole_device_pixels_below_scale_one() {
        assert_eq!(thin_line(1.0), 1.0);
        assert_eq!(thin_line(2.0), 1.0);
        assert!((thin_line(0.5) - 2.0).abs() < 1e-6);
        assert!((thin_line(2.0 / 3.0) - 1.5).abs() < 1e-6);
    }

    // The browser UI of macOS has no zoom button.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_display_list_has_the_button_only_for_a_zoom() {
        let mut fonts = FontContext::for_tests();
        let toolbar = Toolbar::default();
        let mut state = ToolbarState {
            can_go_back: false,
            can_go_forward: false,
            loading: false,
            javascript: false,
            javascript_allowed: true,
            zoom_percent: None,
        };
        let plain = toolbar
            .display_list(&mut fonts, 800.0, 1.0, &state)
            .items
            .len();
        state.zoom_percent = Some(125);
        let zoomed = toolbar
            .display_list(&mut fonts, 800.0, 1.0, &state)
            .items
            .len();
        // The pill and the text.
        assert!(zoomed >= plain + 2, "{plain} {zoomed}");
    }

    #[test]
    fn a_narrow_field_hides_the_zoom_button() {
        assert!(zoom_button_shown(800.0, 1.25));
        assert!(!zoom_button_shown(800.0, 1.0));
        assert!(!zoom_button_shown(800.0, 1.004));
        // The field has its minimum width in a narrow window.
        assert!(!zoom_button_shown(300.0, 1.25));
        assert!(!zoom_button_shown(100.0, 1.25));
        // The button never overlaps the toolbar's buttons when it shows.
        let width = 420.0;
        if zoom_button_shown(width, 1.25) {
            assert!(zoom_rect(width).x >= field_rect(width).x);
        }
    }

    // The browser UI of macOS has no zoom button.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn the_caret_stays_left_of_the_zoom_button() {
        let mut fonts = FontContext::for_tests();
        let mut toolbar = Toolbar::default();
        toolbar
            .address
            .set_text(&"https://example.test/a/b/c".repeat(8));
        toolbar.address.end(false);
        toolbar.focused = true;
        let state = ToolbarState {
            can_go_back: false,
            can_go_forward: false,
            loading: false,
            javascript: false,
            javascript_allowed: true,
            zoom_percent: Some(125),
        };
        let width = 500.0;
        let button = zoom_rect(width);
        let list = toolbar.display_list(&mut fonts, width, 1.0, &state);
        // The caret is the last 1 px wide rect of the field's text.
        let caret = list
            .items
            .iter()
            .filter_map(|item| match item {
                DisplayItem::Rect { rect, color, .. } if *color == ICON && rect.width <= 1.0 => {
                    Some(*rect)
                }
                _ => None,
            })
            .next_back()
            .expect("a caret");
        assert!(caret.x < button.x, "{caret:?} {button:?}");
        assert!(caret.x > field_rect(width).x);
    }
}
