//! The find bar: a field over the top right corner of the page, with the number of
//! the current match, buttons for the previous and the next one, and a close
//! button ([`super::BROWSER_UI`]).

use std::time::{Duration, Instant};

use swb_engine::{FindStep, Found, TextEdit};
use swb_layout::{Point, Rect};
use swb_paint::{DisplayItem, DisplayList};
use swb_text::FontContext;
use winit::keyboard::{Key, NamedKey};

use super::chrome::{CROSS, Look, line_icon, push_underline, round};
use super::host::News;
use super::toolbar::{TOOLBAR_HEIGHT, rect, shape_line, shown_text};
use super::{App, KeyPress};

const WIDTH: f32 = 372.0;
const HEIGHT: f32 = 44.0;
const BUTTON: f32 = 28.0;
const TEXT_SIZE: f32 = 13.0;
const PADDING: f32 = 14.0;
/// The room of the text; the rest has the number of the match and the buttons.
const TEXT_ROOM: f32 = 180.0;

/// How long a page has to say that it finds by itself, before the bar shows.
const PAGE_DECIDES: Duration = Duration::from_millis(100);

/// The page was asked whether it takes the key of the command "find". The bar has the
/// keyboard meanwhile, so that no letter goes to a page that is busy (ADR 0191).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Asked {
    at: Instant,
    /// The bar was open before, with the focus or without.
    before: Option<bool>,
    /// The user wrote in the bar: it stays, whatever the page says.
    typed: bool,
    /// The page took too long.
    late: bool,
}

/// The open find bar.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct FindBar {
    pub(super) text: TextEdit,
    /// The keyboard writes in the bar.
    pub(super) focused: bool,
    found: Found,
    /// What the number belongs to: the bar searched for this text.
    searched: String,
    asked: Option<Asked>,
}

/// A part of the find bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum FindHit {
    Text(f32),
    Previous,
    Next,
    Close,
}

/// The bar in a window `width` CSS px wide.
fn bar_rect(width: f32) -> Rect {
    Rect::new(
        (width - WIDTH - 16.0).max(4.0),
        TOOLBAR_HEIGHT + 8.0,
        WIDTH,
        HEIGHT,
    )
}

/// The button `index` from the right.
fn button_rect(bar: Rect, index: usize) -> Rect {
    Rect::new(
        bar.right() - 8.0 - (index + 1) as f32 * (BUTTON + 1.0),
        bar.y + (HEIGHT - BUTTON) / 2.0,
        BUTTON,
        BUTTON,
    )
}

const BUTTONS: [FindHit; 3] = [FindHit::Close, FindHit::Next, FindHit::Previous];
const UP: &[&[(f32, f32)]] = &[&[(-4.5, 2.2), (0.0, -2.3), (4.5, 2.2)]];
const DOWN: &[&[(f32, f32)]] = &[&[(-4.5, -2.2), (0.0, 2.3), (4.5, -2.2)]];

/// What is at (x, y) in CSS px of the window; `None` outside the bar.
pub(super) fn hit(x: f32, y: f32, width: f32) -> Option<FindHit> {
    let bar = bar_rect(width);
    let p = Point::new(x, y);
    if !bar.contains(p) {
        return None;
    }
    let button = (0..BUTTONS.len()).find(|&k| button_rect(bar, k).contains(p));
    Some(
        button
            .and_then(|k| BUTTONS.get(k).copied())
            .unwrap_or(FindHit::Text(x - bar.x - PADDING)),
    )
}

/// How far the text moves to the left so that the caret stays in its room.
fn shift(caret: f32) -> f32 {
    (caret - TEXT_ROOM + 2.0).max(0.0)
}

impl FindBar {
    /// False for a new bar while the page may still take the key.
    pub(super) fn shows(&self) -> bool {
        self.asked
            .is_none_or(|asked| asked.before.is_some() || asked.typed || asked.late)
    }

    /// True while the page may still take the key: then it keeps its focus.
    pub(super) fn waits(&self) -> bool {
        self.asked.is_some_and(|asked| !asked.typed)
    }

    /// The page is asked now.
    fn ask(&mut self, before: Option<bool>, now: Instant) {
        self.asked = Some(Asked {
            at: now,
            before,
            typed: false,
            late: false,
        });
        self.focused = true;
        self.text.select_all();
    }

    /// The page leaves the key to the browser, and this is its selection. A short one is
    /// the text of the bar, if the user did not write yet. True if the bar searches now.
    fn left_by_page(&mut self, selected: &str) -> bool {
        let Some(asked) = self.asked.take().filter(|asked| !asked.typed) else {
            return false;
        };
        let short = !selected.is_empty() && selected.len() < 200 && !selected.contains('\n');
        if short && asked.before != Some(true) {
            self.text.set_text(selected);
            self.text.select_all();
        }
        !self.text.text().is_empty()
    }

    /// The page took the key. False if the bar goes.
    fn taken_by_page(&mut self) -> bool {
        match self.asked.take() {
            Some(asked) if !asked.typed => {
                self.focused = asked.before == Some(true);
                asked.before.is_some()
            }
            _ => true,
        }
    }

    /// Shows the bar if the page takes too long; returns when that is.
    fn wait(&mut self, now: Instant) -> Option<Instant> {
        let asked = self.asked.as_mut().filter(|asked| !asked.late)?;
        let until = asked.at + PAGE_DECIDES;
        asked.late = until <= now;
        (!asked.late).then_some(until)
    }

    /// The number of the current match and of all of them.
    pub(super) fn note(&self) -> String {
        if self.searched.is_empty() {
            String::new()
        } else {
            format!("{}/{}", self.found.current, self.found.count)
        }
    }

    fn place_cursor(&mut self, fonts: &mut FontContext, x: f32, select: bool) {
        let line = shape_line(fonts, self.text.text(), TEXT_SIZE);
        let x = x + shift(line.x_at(self.text.cursor()));
        self.text.move_to(line.offset_at(x), select);
    }

    /// The caret of the field in a window `width` CSS px wide.
    pub(super) fn caret(&self, fonts: &mut FontContext, width: f32) -> Rect {
        let bar = bar_rect(width);
        let shown = shown_text(&self.text);
        let caret = shape_line(fonts, &shown.text, TEXT_SIZE).x_at(shown.caret);
        let x = bar.x + PADDING - shift(caret) + caret;
        Rect::new(x.round(), bar.y + 14.0, 1.0, HEIGHT - 28.0)
    }

    /// The display list of the bar for a window `width` CSS px wide, and its
    /// rectangle with its shadow.
    pub(super) fn display_list(
        &self,
        fonts: &mut FontContext,
        look: &Look,
        width: f32,
    ) -> (DisplayList, Rect) {
        let colors = look.colors();
        let bar = bar_rect(width);
        let around = Rect::new(bar.x - 1.0, bar.y - 1.0, bar.width + 2.0, bar.height + 2.0);
        let mut items = vec![
            round(around, 11.0, colors.line),
            round(bar, 10.0, colors.bar),
        ];
        let baseline = bar.y + HEIGHT / 2.0 + 4.5;
        let x = bar.x + PADDING;
        items.push(DisplayItem::PushClip(Rect::new(
            x - 1.0,
            bar.y,
            TEXT_ROOM + 2.0,
            HEIGHT,
        )));
        let shown = shown_text(&self.text);
        let line = shape_line(fonts, &shown.text, TEXT_SIZE);
        let start = x - shift(line.x_at(shown.caret));
        let selection = self.text.selection();
        let composing = !shown.composed.is_empty();
        if self.focused && !composing && !selection.is_empty() {
            let (x0, x1) = (line.x_at(selection.start), line.x_at(selection.end));
            items.push(rect(
                Rect::new(start + x0, bar.y + 13.0, x1 - x0, HEIGHT - 26.0),
                colors.selection,
            ));
        }
        line.push_items(&mut items, Point::new(start, baseline), colors.text);
        push_underline(
            &mut items,
            &line,
            &shown,
            Point::new(start, baseline),
            &colors,
        );
        if self.focused && (selection.is_empty() || composing) {
            items.push(rect(self.caret(fonts, width), colors.text));
        }
        items.push(DisplayItem::PopClip);
        let buttons = button_rect(bar, BUTTONS.len() - 1).x;
        let note = shape_line(fonts, &self.note(), 12.0);
        note.push_items(
            &mut items,
            Point::new(buttons - 12.0 - note.width, baseline - 0.5),
            colors.faint,
        );
        items.push(rect(
            Rect::new((buttons - 6.0).round(), bar.y + 12.0, 1.0, HEIGHT - 24.0),
            colors.line,
        ));
        let any = self.found.count > 0;
        for (index, button) in BUTTONS.into_iter().enumerate() {
            let r = button_rect(bar, index);
            match button {
                FindHit::Close => line_icon(&mut items, r, CROSS, colors.text),
                FindHit::Next if any => line_icon(&mut items, r, DOWN, colors.text),
                FindHit::Next => line_icon(&mut items, r, DOWN, colors.line),
                _ if any => line_icon(&mut items, r, UP, colors.text),
                _ => line_icon(&mut items, r, UP, colors.line),
            }
        }
        (DisplayList { items }, around)
    }
}

impl App {
    /// The command "find": opens the bar, or goes to its field. `key`: a page that has the
    /// focus gets the key first and can take it.
    pub(super) fn open_find(&mut self, key: bool) {
        let key = key && !self.toolbar.has_focus();
        // A page in fullscreen has the whole window.
        let fullscreen = self.fullscreen_shown;
        if !fullscreen {
            let before = self.toolbar.find.as_ref().map(|bar| bar.focused);
            let bar = self.toolbar.find.get_or_insert_default();
            if bar.asked.is_some() {
                return;
            }
            bar.ask(before, Instant::now());
            self.toolbar.focused = false;
        }
        self.page.tell(move |h| {
            let taken = key && h.takes("f", false);
            if !fullscreen {
                let selected = (!taken).then(|| h.page.selected_text());
                h.say(News::Find(selected));
            }
        });
    }

    /// The answer of the page to [`App::open_find`]: its selection, or `None` if it took
    /// the key.
    pub(super) fn find_answer(&mut self, selected: Option<&str>) {
        let Some(bar) = &mut self.toolbar.find else {
            return;
        };
        match selected {
            Some(selected) if bar.left_by_page(selected) => self.find(FindStep::Here),
            None if !bar.taken_by_page() => self.toolbar.find = None,
            _ => {}
        }
        self.sync_page_focus();
    }

    /// Shows a bar whose page takes too long; returns when that is.
    pub(super) fn wait_for_find(&mut self) -> Option<Instant> {
        self.toolbar.find.as_mut()?.wait(Instant::now())
    }

    pub(super) fn close_find(&mut self) {
        if self.toolbar.find.take().is_some() {
            self.page.tell(|h| h.page.end_find());
        }
    }

    /// Searches for the text of the bar.
    pub(super) fn find(&mut self, step: FindStep) {
        let Some(bar) = &mut self.toolbar.find else {
            return;
        };
        let text = bar.text.text().to_owned();
        bar.searched.clone_from(&text);
        self.page.tell(move |h| {
            let found = h.page.find(&text, step);
            h.say(News::Found { text, found });
        });
    }

    /// The page searched for `text`.
    pub(super) fn note_found(&mut self, text: &str, found: Found) {
        if let Some(bar) = &mut self.toolbar.find
            && bar.searched == text
        {
            bar.found = found;
        }
    }

    /// The commands "find next" and "find previous".
    pub(super) fn find_step(&mut self, step: FindStep) {
        if self.toolbar.find.is_some() {
            self.find(step);
        } else {
            self.open_find(false);
        }
    }

    pub(super) fn press_find(&mut self, hit: FindHit) {
        match hit {
            FindHit::Text(x) => {
                let select = self.modifiers.shift_key();
                self.toolbar.focused = false;
                if let Some(bar) = &mut self.toolbar.find {
                    bar.focused = true;
                    bar.place_cursor(self.ui_fonts.with(&mut self.page), x, select);
                }
            }
            FindHit::Previous => self.find(FindStep::Previous),
            FindHit::Next => self.find(FindStep::Next),
            FindHit::Close => self.close_find(),
        }
    }

    /// A key press while the find bar has the focus.
    pub(super) fn handle_find_key(&mut self, event: &KeyPress) {
        match &event.logical_key {
            Key::Named(NamedKey::Enter) => {
                let step = if self.modifiers.shift_key() {
                    FindStep::Previous
                } else {
                    FindStep::Next
                };
                self.find(step);
            }
            Key::Named(NamedKey::Escape) => self.close_find(),
            _ => {
                if let Some(asked) = self
                    .toolbar
                    .find
                    .as_mut()
                    .and_then(|bar| bar.asked.as_mut())
                {
                    asked.typed = true;
                }
                self.handle_field_key(event);
                self.find_typed();
            }
        }
    }

    /// Searches again if the text of the bar changed.
    pub(super) fn find_typed(&mut self) {
        let changed = |bar: &FindBar| bar.text.text() != bar.searched;
        if self.toolbar.find.as_ref().is_some_and(changed) {
            self.find(FindStep::Here);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::toolbar::Toolbar;
    use super::*;

    #[test]
    fn the_parts_of_the_bar_answer_at_their_place() {
        let bar = bar_rect(1000.0);
        let at = |r: Rect| hit(r.x + r.width / 2.0, r.y + r.height / 2.0, 1000.0);
        assert_eq!(at(button_rect(bar, 0)), Some(FindHit::Close));
        assert_eq!(at(button_rect(bar, 1)), Some(FindHit::Next));
        assert_eq!(at(button_rect(bar, 2)), Some(FindHit::Previous));
        assert_eq!(
            hit(bar.x + PADDING + 5.0, bar.y + 20.0, 1000.0),
            Some(FindHit::Text(5.0))
        );
        assert_eq!(hit(bar.x - 1.0, bar.y + 20.0, 1000.0), None);
    }

    #[test]
    fn the_bar_has_the_keyboard_while_the_page_decides() {
        let start = Instant::now();
        let asked = |before| {
            let mut bar = FindBar::default();
            bar.ask(before, start);
            bar
        };
        // A new bar does not show yet, but it has the keys.
        let mut bar = asked(None);
        assert!(bar.focused && bar.waits() && !bar.shows());
        assert_eq!(bar.wait(start), Some(start + PAGE_DECIDES));
        assert!(bar.left_by_page("word"), "it searches for the selection");
        assert_eq!(bar.text.text(), "word");
        assert!(bar.shows() && !bar.waits());
        assert_eq!(bar.wait(start), None);
        // The page has a search of its own: the bar goes, or it is as before.
        assert!(!asked(None).taken_by_page());
        let mut bar = asked(Some(false));
        assert!(bar.shows());
        assert!(bar.taken_by_page() && !bar.focused);
        // A busy page: the bar shows, and what the user writes stays.
        let mut bar = asked(None);
        assert_eq!(bar.wait(start + PAGE_DECIDES), None);
        assert!(bar.shows() && bar.waits());
        bar.text.insert("abc");
        bar.asked.as_mut().unwrap().typed = true;
        let mut other = bar.clone();
        assert!(!bar.left_by_page("word"));
        assert_eq!(bar.text.text(), "abc");
        assert!(other.taken_by_page() && other.focused);
        // A long selection is no text to search for.
        let mut bar = asked(None);
        assert!(!bar.left_by_page("two\nlines"));
    }

    #[test]
    fn the_bar_shows_composed_text() {
        let mut fonts = FontContext::for_tests();
        let mut toolbar = Toolbar {
            find: Some(FindBar {
                focused: true,
                ..FindBar::default()
            }),
            ..Toolbar::default()
        };
        let lines = |toolbar: &Toolbar, fonts: &mut FontContext| {
            let find = toolbar.find.as_ref().unwrap();
            let (list, _) = find.display_list(fonts, &Look::default(), 1000.0);
            let caret = find.caret(fonts, 1000.0);
            let y = bar_rect(1000.0).y + HEIGHT / 2.0 + 7.5;
            let under = list.items.iter().find_map(|item| match item {
                DisplayItem::Rect { rect, .. } if rect.height == 1.0 && rect.y == y.round() => {
                    Some(*rect)
                }
                _ => None,
            });
            (caret, under)
        };
        let (empty, none) = lines(&toolbar, &mut fonts);
        assert_eq!(none, None);
        toolbar.field().unwrap().set_composed("ni");
        let (caret, under) = lines(&toolbar, &mut fonts);
        assert!(caret.x > empty.x);
        assert_eq!(under.unwrap().right().round(), caret.x);
        // The address field takes the focus.
        toolbar.focused = true;
        assert!(toolbar.finish_composition(true));
        assert_eq!(toolbar.find.as_ref().unwrap().text.text(), "ni");
        assert_eq!(lines(&toolbar, &mut fonts).1, None);
    }

    #[test]
    fn the_bar_shows_the_number_of_the_match() {
        let mut bar = FindBar::default();
        assert_eq!(bar.note(), "");
        bar.searched = "x".to_owned();
        bar.found = Found {
            count: 7,
            current: 2,
        };
        assert_eq!(bar.note(), "2/7");
    }
}
