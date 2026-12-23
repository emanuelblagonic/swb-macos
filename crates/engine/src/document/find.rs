//! Find in page: the places of a text in the rendered text of the document.
//!
//! The search does not look at case and accents (`c` finds `Č`), and white space
//! is collapsed as it is shown. A match goes through inline elements, not across
//! blocks, line breaks or controls. The text of shadow trees and frames is not
//! searched.

use std::collections::HashMap;

use swb_dom::{Document, Flow, LiveRange, NodeId, local_name};
use swb_layout::Rect;
use swb_style::{StyleMap, Visibility};
use swb_text::FontContext;
use unicode_normalization::UnicodeNormalization;

use super::DocumentState;
use crate::scrollers::Align;
use crate::selection::{Selection, TextPosition, flow_of, text_extents};

/// A character of the searched text, and the bytes of the text node that it
/// comes from.
struct Place {
    node: NodeId,
    start: usize,
    end: usize,
}

/// The rendered text of a document as it is searched. A line feed separates what
/// no match goes across.
#[derive(Default)]
struct Searched {
    chars: Vec<char>,
    places: Vec<Option<Place>>,
}

impl Searched {
    fn separate(&mut self) {
        if self.chars.last().is_some_and(|&c| c != '\n') {
            self.chars.push('\n');
            self.places.push(None);
        }
    }

    fn add(&mut self, node: NodeId, text: &str, (from, to): (usize, usize)) {
        for (start, c) in text.char_indices() {
            if start < from || start >= to {
                continue;
            }
            let place = || {
                Some(Place {
                    node,
                    start,
                    end: start + c.len_utf8(),
                })
            };
            if c.is_whitespace() {
                if self.chars.last().is_some_and(|&c| c != ' ' && c != '\n') {
                    self.chars.push(' ');
                    self.places.push(place());
                }
                continue;
            }
            for folded in fold(c) {
                self.chars.push(folded);
                self.places.push(place());
            }
        }
    }

    fn new(dom: &Document, styles: &StyleMap, extents: &HashMap<NodeId, (u32, u32)>) -> Self {
        let mut searched = Searched::default();
        let mut block = None;
        for node in dom.descendants(NodeId::DOCUMENT) {
            if let Some(&(from, to)) = extents.get(&node) {
                let Some(text) = dom.node(node).as_text() else {
                    continue;
                };
                let around = dom
                    .ancestors(node)
                    .find(|&n| matches!(flow_of(dom, styles, extents, n), Flow::Block));
                if around != block {
                    searched.separate();
                    block = around;
                }
                let visible = dom
                    .parent(node)
                    .and_then(|p| styles.get(p))
                    .is_some_and(|s| s.visibility == Visibility::Visible);
                if visible {
                    searched.add(node, text, (from as usize, to as usize));
                }
            } else if matches!(flow_of(dom, styles, extents, node), Flow::Atomic)
                || dom
                    .get(node)
                    .and_then(|n| n.as_element())
                    .is_some_and(|e| e.is_html_named(&local_name!("br")))
            {
                searched.separate();
            }
        }
        searched
    }

    /// The matches of `query` in tree order; they do not overlap.
    fn matches(&self, query: &str) -> Vec<Selection> {
        let mut wanted: Vec<char> = Vec::new();
        for c in query.chars() {
            if c.is_whitespace() {
                if wanted.last() != Some(&' ') {
                    wanted.push(' ');
                }
            } else {
                wanted.extend(fold(c));
            }
        }
        let mut found = Vec::new();
        let Some(&first) = wanted.first() else {
            return found;
        };
        let mut at = 0;
        while let Some(part) = self.chars.get(at..at + wanted.len()) {
            if part.first() != Some(&first) || part != wanted {
                at += 1;
                continue;
            }
            let place = |k: usize| self.places.get(k).and_then(Option::as_ref);
            if let (Some(start), Some(end)) = (place(at), place(at + wanted.len() - 1)) {
                let position = |node, offset| TextPosition { node, offset };
                found.push(Selection::between(
                    position(start.node, start.start),
                    position(end.node, end.end),
                ));
            }
            at += wanted.len();
        }
        found
    }
}

/// The character without case and without the accents of European scripts. The
/// marks of other scripts are letters of their own (Hangul and kana stay whole).
fn fold(c: char) -> impl Iterator<Item = char> {
    let whole = matches!(c, '\u{3040}'..='\u{30ff}' | '\u{ac00}'..='\u{d7a3}');
    let parts = (!whole).then(|| std::iter::once(c).nfd());
    parts
        .into_iter()
        .flatten()
        .filter(|c| !matches!(c, '\u{300}'..='\u{36f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}'))
        .chain(whole.then_some(c))
        .flat_map(char::to_lowercase)
}

impl DocumentState {
    /// The matches of `query` in the rendered text, in tree order.
    pub(crate) fn find_text(&mut self, query: &str, fonts: &mut FontContext) -> Vec<Selection> {
        self.update_layout(fonts);
        let (Some(styles), Some(tree)) = (&self.styles, &self.fragments) else {
            return Vec::new();
        };
        Searched::new(&self.dom, styles, &text_extents(tree)).matches(query)
    }

    /// The first rectangle of a match, in viewport coordinates.
    pub(crate) fn match_rect(&mut self, found: &Selection) -> Option<Rect> {
        let rects = self.script_range_rects(LiveRange {
            start: found.anchor,
            end: found.focus,
        });
        rects
            .first()
            .map(|r| Rect::new(r.x as f32, r.y as f32, r.width as f32, r.height as f32))
    }

    /// Scrolls a match into view. Returns true if something scrolled.
    pub(crate) fn reveal_match(&mut self, found: &Selection) -> bool {
        let (Some(rect), Some(parent)) =
            (self.match_rect(found), self.dom.parent(found.anchor.node))
        else {
            return false;
        };
        let rect = Rect::new(
            rect.x + self.scroll.x,
            rect.y + self.scroll.y,
            rect.width,
            rect.height,
        );
        let align = Align::CenterIfNeeded(None);
        self.reveal(parent, rect, align, align, swb_web::ScrollMotion::Auto)
    }
}

#[cfg(test)]
mod tests {
    use super::fold;

    #[test]
    fn only_accents_go() {
        let folded = |text: &str| text.chars().flat_map(fold).collect::<String>();
        assert_eq!(folded("\u{10c}\u{c9}e\u{301}\u{df}"), "cee\u{df}");
        // Kana, Hangul and the vowel signs of Devanagari are letters.
        for text in ["\u{304c}", "\u{ac01}", "\u{915}\u{93e}"] {
            assert_eq!(folded(text), text);
        }
    }
}
