//! The pages and bookmarks that fit what the user types in the address field
//! ([`Profile::suggestions`](super::profile::Profile::suggestions)). They come from
//! this machine only.

use swb_layout::{Point, Rect};
use swb_paint::DisplayList;
use swb_text::FontContext;

use super::App;
use super::chrome::{
    Look, field_rect, fitted_line, round, short_address, star_icon, with_visible_host,
};
use super::profile::Suggestion;
use super::toolbar::TOOLBAR_HEIGHT;

/// The most suggestions.
const COUNT: usize = 8;
const ROW: f32 = 34.0;
const PADDING: f32 = 6.0;
const TEXT_SIZE: f32 = 13.0;

/// The list under the address field, from when the field has the focus.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Suggestions {
    /// The text that the rows belong to; when the field has another one, the user
    /// edited it.
    text: String,
    /// What the user typed, while the field shows a row.
    typed: String,
    rows: Vec<Suggestion>,
    selected: Option<usize>,
    pub(super) hover: Option<usize>,
}

impl Suggestions {
    pub(super) fn is_open(&self) -> bool {
        !self.rows.is_empty()
    }

    /// Selects the row `step` further; past the ends is the typed text. Returns the
    /// text for the field.
    fn step(&mut self, step: isize) -> String {
        let count = self.rows.len() as isize;
        // -1 is the typed text.
        let now = self.selected.map_or(-1, |k| k as isize);
        let next = (now + 1 + step).rem_euclid(count + 1) - 1;
        self.selected = usize::try_from(next).ok();
        let row = self.selected.and_then(|k| self.rows.get(k));
        self.text = row.map_or_else(|| self.typed.clone(), |row| row.url.clone());
        self.text.clone()
    }

    pub(super) fn display_list(
        &self,
        fonts: &mut FontContext,
        look: &Look,
        width: f32,
    ) -> (DisplayList, Rect) {
        let colors = look.colors();
        let list = list_rect(self.rows.len(), width);
        let around = Rect::new(
            list.x - 1.0,
            list.y - 1.0,
            list.width + 2.0,
            list.height + 2.0,
        );
        let mut items = vec![
            round(around, 11.0, colors.line),
            round(list, 10.0, colors.bar),
        ];
        for (index, row) in self.rows.iter().enumerate() {
            let r = row_rect(list, index);
            if self.selected == Some(index) || self.hover == Some(index) {
                items.push(round(r, 6.0, colors.hover));
            }
            let baseline = r.y + ROW / 2.0 + 4.5;
            let mut x = r.x + 10.0;
            if row.bookmark {
                star_icon(
                    &mut items,
                    Rect::new(x - 4.0, r.y, 22.0, ROW),
                    true,
                    colors.accent,
                );
            }
            x += 26.0;
            let room = (r.right() - x - 10.0).max(0.0);
            let title = if row.title.is_empty() {
                with_visible_host(fonts, short_address(&row.url), room * 0.55)
            } else {
                row.title.clone()
            };
            let title = fitted_line(fonts, &title, TEXT_SIZE, room * 0.55);
            let title_width = title.width;
            title.push_items(&mut items, Point::new(x, baseline), colors.text);
            if !row.title.is_empty() {
                x += title_width + 12.0;
                let rest = (r.right() - x - 10.0).max(0.0);
                let address = with_visible_host(fonts, short_address(&row.url), rest);
                fitted_line(fonts, &address, TEXT_SIZE, rest).push_items(
                    &mut items,
                    Point::new(x, baseline),
                    colors.faint,
                );
            }
        }
        (DisplayList { items }, around)
    }
}

fn list_rect(rows: usize, width: f32) -> Rect {
    let field = field_rect(width);
    Rect::new(
        field.x,
        TOOLBAR_HEIGHT + 2.0,
        field.width,
        rows as f32 * ROW + 2.0 * PADDING,
    )
}

fn row_rect(list: Rect, index: usize) -> Rect {
    Rect::new(
        list.x + PADDING,
        list.y + PADDING + index as f32 * ROW,
        list.width - 2.0 * PADDING,
        ROW,
    )
}

/// The row at (x, y) in CSS px of the window; the border counts as the row beside
/// it.
pub(super) fn hit(list: &Suggestions, x: f32, y: f32, width: f32) -> Option<usize> {
    let r = list_rect(list.rows.len(), width);
    let last = list.rows.len().checked_sub(1)?;
    r.contains(Point::new(x, y))
        .then(|| (((y - r.y - PADDING) / ROW).max(0.0) as usize).min(last))
}

impl App {
    /// The list follows the text of the address field.
    pub(super) fn sync_suggestions(&mut self) {
        if !self.toolbar.focused {
            self.toolbar.suggestions = None;
            return;
        }
        let text = self.toolbar.address.text();
        let Some(list) = &mut self.toolbar.suggestions else {
            // The field got the focus: it shows the address of the page, which the
            // user did not type.
            self.toolbar.suggestions = Some(Suggestions {
                text: text.to_owned(),
                ..Suggestions::default()
            });
            return;
        };
        if list.text != text
            && let Some(profile) = &self.profile
        {
            *list = Suggestions {
                rows: profile.suggestions(text, COUNT),
                text: text.to_owned(),
                typed: text.to_owned(),
                ..Suggestions::default()
            };
        }
    }

    /// The up and down keys go through the open list. False without one.
    pub(super) fn step_suggestion(&mut self, step: isize) -> bool {
        let Some(list) = self.toolbar.suggestions.as_mut().filter(|l| l.is_open()) else {
            return false;
        };
        let text = list.step(step);
        self.toolbar.address.set_text(&text);
        true
    }

    /// Escape closes the list first. False without an open one.
    pub(super) fn close_suggestions(&mut self) -> bool {
        let Some(list) = self.toolbar.suggestions.as_mut().filter(|l| l.is_open()) else {
            return false;
        };
        list.rows.clear();
        self.toolbar.address.text().clone_into(&mut list.text);
        true
    }

    pub(super) fn follow_suggestion(&mut self, index: usize) {
        let list = self.toolbar.suggestions.take();
        if let Some(row) = list.and_then(|list| list.rows.into_iter().nth(index)) {
            self.toolbar.address.set_text(&row.url);
            self.navigate_to_input();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list() -> Suggestions {
        let row = |url: &str| Suggestion {
            url: url.to_owned(),
            title: String::new(),
            bookmark: false,
        };
        Suggestions {
            typed: "a".to_owned(),
            rows: vec![row("https://a.test/"), row("https://b.test/")],
            ..Suggestions::default()
        }
    }

    #[test]
    fn the_keys_go_round_the_rows_and_the_typed_text() {
        let mut list = list();
        assert_eq!(list.step(1), "https://a.test/");
        assert_eq!(list.step(1), "https://b.test/");
        assert_eq!(list.step(1), "a");
        assert_eq!(list.step(-1), "https://b.test/");
        assert_eq!(list.text, "https://b.test/", "no edit of the user");
    }

    #[test]
    fn the_rows_answer_at_their_place() {
        let list = list();
        let r = list_rect(2, 1000.0);
        for index in 0..2 {
            let row = row_rect(r, index);
            assert_eq!(hit(&list, row.x + 5.0, row.y + 5.0, 1000.0), Some(index));
        }
        assert_eq!(hit(&list, r.x + 5.0, r.bottom() + 1.0, 1000.0), None);
        assert_eq!(
            hit(&Suggestions::default(), r.x + 5.0, r.y + 1.0, 1000.0),
            None
        );
    }
}
