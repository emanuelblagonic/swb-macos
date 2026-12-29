//! The context of one edit: the DOM with its record of changes, the styles
//! from before the edit, the editing host and the caret.

use swb_dom::{Attribute, Boundary, Document, NodeId};
use swb_style::StyleMap;

use super::edits::Edits;
use super::flow::{Kind, NBSP, Paragraph, Place, View, around, to_u32};
use super::style::StyleChange;

/// A place that stays valid while the nodes around it change: relative to a
/// node, not to an index in its parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Spot {
    /// An offset in a text node.
    Text(NodeId, usize),
    Before(NodeId),
    After(NodeId),
    /// The start of an element.
    In(NodeId),
}

impl Spot {
    /// The spot of boundary point `b`.
    pub(crate) fn of(dom: &Document, b: Boundary) -> Spot {
        if dom.char_data(b.node).is_some() {
            return Spot::Text(b.node, b.offset as usize);
        }
        if let Some(child) = super::flow::child_at(dom, b) {
            return Spot::Before(child);
        }
        match dom.node(b.node).last_child() {
            Some(last) => Spot::After(last),
            None => Spot::In(b.node),
        }
    }

    /// The node that the spot is relative to.
    pub(crate) fn node(self) -> NodeId {
        match self {
            Spot::Text(node, _) | Spot::Before(node) | Spot::After(node) | Spot::In(node) => node,
        }
    }

    pub(crate) fn boundary(self, dom: &Document) -> Boundary {
        match self {
            Spot::Text(node, offset) => {
                let len = dom.char_data(node).map_or(0, str::len);
                Boundary::new(node, to_u32(offset.min(len)))
            }
            Spot::Before(node) => around(dom, node, false),
            Spot::After(node) => around(dom, node, true),
            Spot::In(node) => Boundary::new(node, 0),
        }
    }
}

/// What typed text gets beyond the style of its place, until the caret
/// moves: the inline elements that a deletion or a new paragraph dropped,
/// and the style commands at the caret.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Typing {
    /// Elements to make around the text, the outermost first.
    pub(crate) wrappers: Vec<(String, Vec<Attribute>)>,
    /// The style commands to run on the text after that.
    pub(crate) changes: Vec<StyleChange>,
}

impl Typing {
    pub(crate) fn is_empty(&self) -> bool {
        self.wrappers.is_empty() && self.changes.is_empty()
    }
}

/// The context of one edit.
pub(crate) struct Cx<'a> {
    pub(crate) edits: Edits<'a>,
    /// The styles from before the edit; an element that the edit made has
    /// none.
    pub(crate) styles: Option<&'a StyleMap>,
    /// The editing host.
    pub(crate) root: NodeId,
    /// `contenteditable="plaintext-only"`.
    pub(crate) plain: bool,
    /// The element of a new paragraph (`defaultParagraphSeparator`).
    pub(crate) separator: &'static str,
    /// `styleWithCSS`.
    pub(crate) css: bool,
    /// True while text replaces the selection.
    pub(crate) replacing: bool,
    /// The style of the next typed text.
    pub(crate) typing: Typing,
    /// The selection that the edit leaves: the start and the end.
    pub(crate) selection: (Spot, Spot),
    /// The start of the text that the edit typed.
    pub(crate) typed_from: Option<Spot>,
}

impl Cx<'_> {
    pub(crate) fn dom(&self) -> &Document {
        self.edits.dom()
    }

    pub(crate) fn view(&self) -> View<'_> {
        View {
            dom: self.edits.dom(),
            styles: self.styles,
            copies: Some(self.edits.copies()),
            root: self.root,
            editable: true,
        }
    }

    pub(crate) fn set_caret(&mut self, spot: Spot) {
        self.selection = (spot, spot);
    }

    /// The start and the end of the selection as boundary points.
    pub(crate) fn range(&self) -> (Boundary, Boundary) {
        let dom = self.dom();
        (
            self.selection.0.boundary(dom),
            self.selection.1.boundary(dom),
        )
    }

    pub(crate) fn is_collapsed(&self) -> bool {
        self.selection.0 == self.selection.1
    }

    /// The place of the caret (the start of the selection). A caret in an
    /// empty element without a line (`<p></p>`) is in it: Chromium moves it
    /// to the next paragraph, or drops the text if there is none (a
    /// departure).
    pub(crate) fn caret(&self) -> Option<Place> {
        let view = self.view();
        let b = self.selection.0.boundary(self.dom());
        let raw = view.raw_paragraph_at(b);
        if !raw.exists() && (raw.block != self.root || b.node != self.root) && view.is_bare(&raw) {
            return Some(Place {
                paragraph: raw,
                at: 0,
            });
        }
        view.place(b)
    }

    /// The places of the start and the end of a selection that is not
    /// collapsed and covers something.
    pub(crate) fn selected(&self) -> Option<(Place, Place)> {
        if self.is_collapsed() {
            return None;
        }
        let (start, end) = self.range();
        let view = self.view();
        self.in_order(view.place(start)?, view.place_of_end(end)?)
    }

    /// The places, if there is something between them.
    pub(crate) fn in_order(&self, from: Place, to: Place) -> Option<(Place, Place)> {
        let (a, b) = (from.start(self.dom()), to.start(self.dom()));
        match self.dom().compare_boundaries(a, b) {
            std::cmp::Ordering::Less => Some((from, to)),
            std::cmp::Ordering::Equal if from.at < to.at => Some((from, to)),
            _ => None,
        }
    }

    /// The outermost inline element around `node` (or `node` itself): a
    /// child of a block.
    pub(crate) fn top_inline(&self, node: NodeId) -> NodeId {
        let view = self.view();
        let mut top = node;
        while let Some(parent) = self.dom().parent(top) {
            if parent == self.root || !view.is_inline(parent) {
                break;
            }
            top = parent;
        }
        top
    }

    /// The inline elements around `node` (itself included), the innermost
    /// first.
    pub(crate) fn inline_chain(&self, node: NodeId) -> Vec<NodeId> {
        let view = self.view();
        std::iter::once(node)
            .chain(self.dom().ancestors(node))
            .skip_while(|&n| self.dom().element(n).is_none())
            .take_while(|&n| view.is_inline(n))
            .collect()
    }

    /// The elements to make around typed text so that it looks as the text
    /// in `node`: the inline elements around it except links.
    pub(crate) fn wrappers_of(&self, node: NodeId) -> Vec<(String, Vec<Attribute>)> {
        let mut wrappers: Vec<_> = self
            .inline_chain(node)
            .into_iter()
            .filter_map(|n| {
                let element = self.dom().element(n)?;
                let name: &str = element.local_name();
                (name != "a").then(|| (name.to_owned(), element.attributes().to_vec()))
            })
            .collect();
        wrappers.reverse();
        wrappers
    }

    /// True if nothing in `node` is visible: no text but white space that
    /// collapses, no object, no line break.
    pub(crate) fn is_vacant(&self, node: NodeId) -> bool {
        let view = self.view();
        // The places to go on: the first thing that shows ends the search, so
        // a long list of children is not collected.
        let mut stack = vec![(node, false)];
        while let Some((n, is_child)) = stack.pop() {
            if is_child && let Some(next) = self.dom().node(n).next_sibling() {
                stack.push((next, true));
            }
            match view.kind(n) {
                Kind::Skip => {}
                Kind::Text => {
                    let text = self.dom().char_data(n).unwrap_or_default();
                    if !text.is_empty() && !view.is_blank(n, text) {
                        return false;
                    }
                }
                Kind::Inline | Kind::Block => {
                    stack.extend(self.dom().node(n).first_child().map(|c| (c, true)));
                }
                Kind::Br | Kind::Atom | Kind::Rule | Kind::Island => return false,
            }
        }
        true
    }

    /// True if a sibling after (or before) `node` shows something.
    pub(crate) fn is_beside(&self, node: NodeId, after: bool) -> bool {
        let next = |n: NodeId| {
            let node = self.dom().node(n);
            if after {
                node.next_sibling()
            } else {
                node.prev_sibling()
            }
        };
        std::iter::successors(next(node), |&n| next(n)).any(|n| !self.is_vacant(n))
    }

    /// True if a sibling after `node` shows something.
    pub(crate) fn is_followed(&self, node: NodeId) -> bool {
        self.is_beside(node, true)
    }

    /// True if `node` is (still) in the host, or is the host.
    pub(crate) fn is_inside(&self, node: NodeId) -> bool {
        node == self.root || self.dom().ancestors(node).any(|a| a == self.root)
    }

    /// Removes `node` if it is vacant, then the elements around it that this
    /// leaves vacant, up to `limit` (which stays).
    pub(crate) fn prune(&mut self, node: NodeId, limit: NodeId) {
        let mut current = node;
        while current != limit
            && current != self.root
            && let Some(parent) = self.dom().parent(current)
            && self.is_vacant(current)
        {
            self.edits.remove(current);
            current = parent;
        }
    }

    /// Joins the text node `node` with the text node right before it, if
    /// there is one. The selection follows.
    pub(crate) fn join_with_previous(&mut self, node: NodeId) {
        let Some(previous) = self.dom().node(node).prev_sibling() else {
            return;
        };
        let view = self.view();
        if view.kind(node) != Kind::Text || view.kind(previous) != Kind::Text {
            return;
        }
        let text = self.dom().char_data(node).unwrap_or_default().to_owned();
        let len = self.dom().char_data(previous).map_or(0, str::len);
        self.edits.replace_text(previous, len, 0, &text);
        self.edits.remove(node);
        let moved = |spot: Spot| match spot {
            Spot::Text(n, offset) if n == node => Spot::Text(previous, len + offset),
            Spot::Before(n) if n == node => Spot::Text(previous, len),
            Spot::After(n) if n == node => Spot::Text(previous, len + text.len()),
            spot => spot,
        };
        self.selection = (moved(self.selection.0), moved(self.selection.1));
    }

    /// Replaces the bytes `from..to` of the text node `node` with `new`, and
    /// gives the white space around it the form in which it shows: Chromium's
    /// pattern (measured), no-break spaces that alternate with spaces.
    /// `spaces` are the numbers of visible white space characters right
    /// before `from` and right after `to`; other white space there goes.
    /// Returns the offsets of the start and the end of `new` as it is now: a
    /// space can become a no-break space, which has more bytes.
    pub(crate) fn splice(
        &mut self,
        node: NodeId,
        (from, to): (usize, usize),
        new: &str,
        spaces: (usize, usize),
    ) -> (usize, usize) {
        let Some(text) = self.dom().char_data(node) else {
            return (from, from);
        };
        let (collapses, breaks) = self.view().white_space(node);
        if !collapses {
            self.edits.replace_text(node, from, to - from, new);
            return (from, from + new.len());
        }
        // A preserved line break is the edge of a line, not a space.
        let is_break = |c: char| breaks && c == '\n';
        let is_space = |c: char| c == NBSP || swb_dom::is_html_whitespace(c) && !is_break(c);
        let before = text.get(..from).unwrap_or_default();
        let after = text.get(to..).unwrap_or_default();
        let left = before.trim_end_matches(is_space).len();
        let right = to + (after.len() - after.trim_start_matches(is_space).len());
        let mut middle = String::new();
        middle.extend(std::iter::repeat_n(' ', spaces.0));
        let head = middle.len();
        middle.push_str(new);
        let tail = middle.len();
        middle.extend(std::iter::repeat_n(' ', spaces.1));
        let at_edge = |c: Option<char>| c.is_none_or(is_break);
        let first = at_edge(text.get(..left).and_then(|t| t.chars().next_back()));
        let last = at_edge(text.get(right..).and_then(|t| t.chars().next()));
        let (shown, [start, end]) = shown_spaces(&middle, [head, tail], first, last);
        // One change that covers only what differs.
        let old = text.get(left..right).unwrap_or_default().to_owned();
        let prefix = common_prefix(&old, &shown);
        let suffix = common_suffix(&old[prefix..], &shown[prefix..]);
        self.edits.replace_text(
            node,
            left + prefix,
            old.len() - prefix - suffix,
            &shown[prefix..shown.len() - suffix],
        );
        (left + start, left + end)
    }
}

/// `text` with its runs of white space in the form in which they show, and
/// the places of the offsets `marks` in it. `first` and `last`: the text is at the
/// start and at the end of its node.
fn shown_spaces(text: &str, marks: [usize; 2], first: bool, last: bool) -> (String, [usize; 2]) {
    let is_space = |c: char| c == NBSP || swb_dom::is_html_whitespace(c);
    let mut out = String::with_capacity(text.len());
    let mut places = [None; 2];
    let mut rest = text;
    while !rest.is_empty() {
        let at = text.len() - rest.len();
        let word = rest.find(is_space).unwrap_or(rest.len());
        for (mark, place) in marks.into_iter().zip(&mut places) {
            if place.is_none() && mark <= at + word {
                *place = Some(out.len() + (mark - at));
            }
        }
        out.push_str(&rest[..word]);
        rest = &rest[word..];
        let run = rest.len() - rest.trim_start_matches(is_space).len();
        if run == 0 {
            continue;
        }
        let count = rest[..run].chars().count();
        let edge = (first && out.is_empty()) || (last && run == rest.len());
        let run_at = text.len() - rest.len();
        for (i, (offset, _)) in rest[..run].char_indices().enumerate() {
            for (mark, place) in marks.into_iter().zip(&mut places) {
                if place.is_none() && mark <= run_at + offset {
                    *place = Some(out.len());
                }
            }
            let end = last && run == rest.len() && i + 1 == count;
            let hard = end || (i % 2 == 0 && (count > 1 || edge));
            out.push(if hard { NBSP } else { ' ' });
        }
        rest = &rest[run..];
    }
    let places = places.map(|place| place.unwrap_or(out.len()));
    (out, places)
}

fn common_prefix(a: &str, b: &str) -> usize {
    a.chars()
        .zip(b.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum()
}

fn common_suffix(a: &str, b: &str) -> usize {
    a.chars()
        .rev()
        .zip(b.chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum()
}

/// The number of visible white space characters before (or after) offset
/// `at` of a paragraph, in the node of the caret there.
pub(crate) fn spaces_at(paragraph: &Paragraph, node: NodeId, at: usize, after: bool) -> usize {
    let is_space = |c: &char| *c == NBSP || swb_dom::is_html_whitespace(*c);
    // The part of the text that is in the node.
    let mut range: Option<(usize, usize)> = None;
    for p in paragraph.pieces.iter().filter(|p| p.node == node) {
        range = Some((range.map_or(p.at, |r| r.0), p.at + p.len));
    }
    let Some((start, end)) = range else {
        return 0;
    };
    let text = if after {
        paragraph.text.get(at.max(start)..end)
    } else {
        paragraph.text.get(start..at.min(end))
    };
    let text = text.unwrap_or_default();
    if after {
        text.chars().take_while(is_space).count()
    } else {
        text.chars().rev().take_while(is_space).count()
    }
}

impl Place {
    /// The boundary point of the start of the paragraph.
    pub(crate) fn start(&self, dom: &Document) -> Boundary {
        self.paragraph.start_boundary(dom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_show_as_in_chrome() {
        let show =
            |text: &str, first, last| shown_spaces(text, [0; 2], first, last).0.replace(NBSP, "_");
        assert_eq!(show(" ", false, false), " ");
        assert_eq!(show(" ", false, true), "_");
        assert_eq!(show(" b", true, false), "_b");
        assert_eq!(show("  ", false, false), "_ ");
        assert_eq!(show("  ", false, true), "__");
        assert_eq!(show("   c", false, true), "_ _c");
        assert_eq!(show("a  b c ", false, true), "a_ b c_");
        assert_eq!(shown_spaces("a  b", [2, 4], false, false).1, [3, 5]);
        assert_eq!(shown_spaces("ni ", [0, 3], true, true).1, [0, 4]);
    }
}
