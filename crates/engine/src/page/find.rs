//! Find in page ([`crate::document`]'s `find.rs` has the search).

use super::Page;
use crate::selection::Selection;

/// Which match [`Page::find`] goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindStep {
    /// The match at the current place, else the first one from the top of the
    /// viewport on: the user types the text.
    Here,
    /// The next one, after the last one the first.
    Next,
    /// The one before, before the first one the last.
    Previous,
}

/// The result of [`Page::find`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// The number of matches.
    pub count: usize,
    /// The number of the current one, from 1; 0 without a match.
    pub current: usize,
}

impl Page {
    /// Finds `text` in the page's document (not in its frames), goes to a match,
    /// selects it and scrolls it into view.
    pub fn find(&mut self, text: &str, step: FindStep) -> Found {
        let Some(matches) = self
            .parts()
            .map(|(doc, fonts)| doc.find_text(text, fonts))
            .filter(|m| !m.is_empty())
        else {
            self.found = None;
            self.set_selection(None);
            return Found::default();
        };
        let index = self.match_index(&matches, step);
        let Some(&found) = matches.get(index) else {
            return Found::default();
        };
        self.found = Some((found, index));
        self.set_selection(Some(found));
        if let Some((doc, _)) = self.parts()
            && doc.reveal_match(&found)
        {
            self.update_hover(false);
            self.note_scroll(None);
        }
        Found {
            count: matches.len(),
            current: index + 1,
        }
    }

    fn match_index(&mut self, matches: &[Selection], step: FindStep) -> usize {
        let last = matches.len() - 1;
        let current = self.found.map(|(found, index)| {
            // The page may have changed: the place of the match counts, else its number.
            let same = matches.iter().position(|m| m.anchor == found.anchor);
            (same.is_some(), same.unwrap_or(index.min(last)))
        });
        match (step, current) {
            (FindStep::Here, Some((true, index))) => index,
            (FindStep::Next, Some((_, index))) => (index + 1) % matches.len(),
            (FindStep::Previous, Some((_, index))) => index.checked_sub(1).unwrap_or(last),
            _ => {
                let Some((doc, _)) = self.parts() else {
                    return 0;
                };
                // The places mostly grow in tree order; a look at each of many
                // matches would take long on a large page.
                let first =
                    matches.partition_point(|m| doc.match_rect(m).is_none_or(|r| r.y < 0.0));
                if first <= last { first } else { 0 }
            }
        }
    }

    /// The user closed the search: the next one starts from the viewport again.
    pub fn end_find(&mut self) {
        self.found = None;
    }
}
