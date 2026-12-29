//! Deleting: the range that a key deletes, and the deletion of a range with
//! the joining of the paragraphs at its ends.
//!
//! The rules are Chromium's (measured; the cases are in
//! `crates/engine/tests/editing/`): the elements that a deletion leaves
//! without content go, a paragraph that loses all its text keeps a `<br>`,
//! the text of a joined paragraph keeps the look that the page gave it.
//! <https://w3c.github.io/editing/docs/execCommand/#deleting-the-selection>

use std::cmp::Ordering;

use swb_dom::{Attribute, Boundary, Document, NodeId};

use super::cx::{Cx, Spot, Typing, spaces_at};
use super::flow::{Break, Kind, OBJECT, Paragraph, Place, around, child_at};

/// How much a delete command deletes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unit {
    Character,
    Word,
    /// To the end of the line, whose offset in the paragraph the caller
    /// knows from the layout (`None`: the end of the paragraph).
    Line(Option<usize>),
}

/// What a deletion of the selection takes: the content between two places,
/// and the blocks that are not editable at its ends.
struct Deletion {
    from: Option<Place>,
    to: Option<Place>,
    islands: Vec<NodeId>,
}

/// What a delete command deletes.
#[derive(Clone, Debug)]
pub(crate) enum Target {
    /// The content between two places.
    Range(Box<(Place, Place)>),
    /// An `<hr>`, or a block object.
    Object(NodeId),
    /// The empty block of the caret, or its list.
    Block(NodeId),
}

impl Cx<'_> {
    /// What Backspace (or Delete with `forward`) deletes at the caret.
    pub(crate) fn delete_target(&self, unit: Unit, forward: bool) -> Option<Target> {
        let place = self.caret()?;
        let text = &place.paragraph.text;
        let at = place.at;
        let other = if forward {
            match unit {
                Unit::Character => place.paragraph.next_character(at),
                Unit::Word => place.paragraph.next_word(at).or(Some(text.len())),
                Unit::Line(end) => Some(end.unwrap_or(text.len())),
            }
            .filter(|&end| end > at)
        } else {
            match unit {
                Unit::Character => backspace_start(text, at),
                Unit::Word => place.paragraph.previous_word(at).or(Some(0)),
                Unit::Line(start) => Some(start.unwrap_or(0)),
            }
            .filter(|&start| start < at)
        };
        if let Some(other) = other.filter(|_| !text.is_empty()) {
            let mut end = place.clone();
            end.at = other;
            let (from, to) = if forward { (place, end) } else { (end, place) };
            return Some(match rule_of(&from.paragraph) {
                Some(rule) => Target::Object(rule),
                None => Target::Range(Box::new((from, to))),
            });
        }
        let view = self.view();
        if forward {
            let next = view.next_paragraph(&place.paragraph)?;
            if let Some(rule) = rule_of(&next) {
                return Some(Target::Object(rule));
            }
            self.can_join(&place.paragraph, &next).then(|| {
                Target::Range(Box::new((
                    place,
                    Place {
                        paragraph: next,
                        at: 0,
                    },
                )))
            })
        } else {
            let Some(previous) = view.previous_paragraph(&place.paragraph) else {
                return self.lone_block(&place.paragraph).map(Target::Block);
            };
            if let Some(rule) = rule_of(&previous) {
                return Some(Target::Object(rule));
            }
            let at = previous.text.len();
            let from = Place {
                paragraph: previous,
                at,
            };
            self.can_join(&from.paragraph, &place.paragraph)
                .then(|| Target::Range(Box::new((from, place))))
        }
    }

    /// The empty block that Backspace at the start of the host removes: the
    /// only content of the host (Chromium keeps an empty first paragraph that
    /// another follows).
    fn lone_block(&self, paragraph: &Paragraph) -> Option<NodeId> {
        if !paragraph.is_empty()
            || paragraph.block == self.root
            || self.view().next_paragraph(paragraph).is_some()
        {
            return None;
        }
        Some(paragraph.block)
    }

    /// The table cell that contains `node`, inside the host.
    pub(crate) fn cell_of(&self, node: NodeId) -> Option<NodeId> {
        let view = self.view();
        std::iter::once(node)
            .chain(self.dom().ancestors(node))
            .take_while(|&n| n != self.root)
            .find(|&n| {
                ["td", "th", "caption"]
                    .iter()
                    .any(|name| view.is_named(n, name))
            })
    }

    /// True if two paragraphs can become one: the second is not in a table
    /// cell that the first is outside of (Chromium; the text after a table
    /// joins the last cell).
    fn can_join(&self, first: &Paragraph, second: &Paragraph) -> bool {
        match self.cell_of(second.block) {
            None => true,
            Some(cell) => {
                cell == first.block || self.dom().ancestors(first.block).any(|n| n == cell)
            }
        }
    }

    /// Deletes a target of [`Cx::delete_target`] and puts the caret there.
    pub(crate) fn delete_found(&mut self, target: Target) {
        match target {
            Target::Range(range) => self.delete_places(&range.0, &range.1),
            Target::Object(node) => {
                let caret = self.caret().map(|p| p.boundary(self.dom()));
                let spot = caret.map(|b| Spot::of(self.dom(), b));
                self.edits.remove(node);
                if let Some(spot) = spot {
                    self.set_caret(spot);
                }
            }
            Target::Block(block) => self.remove_lone_block(block),
        }
    }

    /// Removes the empty block that is all the content of the host. A list
    /// becomes an empty paragraph.
    fn remove_lone_block(&mut self, block: NodeId) {
        let view = self.view();
        let list_item = view.is_named(block, "li");
        let inner = self.caret().map(|p| p.boundary(self.dom()).node);
        let mut wrappers = inner.map(|n| self.wrappers_of(n)).unwrap_or_default();
        if wrappers.is_empty() {
            wrappers = std::mem::take(&mut self.typing.wrappers);
        }
        let mut top = block;
        while let Some(parent) = self.dom().parent(top).filter(|&p| p != self.root) {
            top = parent;
        }
        let place = (self.root, self.dom().node(top).next_sibling());
        self.edits.remove(top);
        self.typing = Typing {
            wrappers,
            changes: Vec::new(),
        };
        if list_item
            && let Some(paragraph) = self.edits.element("div")
            && let Some(br) = self.edits.element("br")
        {
            self.edits.insert(place.0, paragraph, place.1);
            self.edits.insert(paragraph, br, None);
            self.set_caret(Spot::Before(br));
        } else {
            self.set_caret(match place.1 {
                Some(next) => Spot::Before(next),
                None => Spot::In(self.root),
            });
        }
    }

    /// Deletes the selection, if it covers something. Returns true if it
    /// did.
    pub(crate) fn delete_selection(&mut self) -> bool {
        if self.is_collapsed() {
            return false;
        }
        let Deletion { from, to, islands } = self.deletion();
        // Where the selection starts, if only islands go.
        let caret = from.as_ref().filter(|_| !islands.is_empty());
        let caret = caret.map(|from| Spot::of(self.dom(), from.boundary(self.dom())));
        let range = from.zip(to).and_then(|(from, to)| self.in_order(from, to));
        if let Some((from, to)) = &range {
            self.delete_places(from, to);
        } else {
            self.set_caret(caret.unwrap_or(self.selection.0));
        }
        let deletes = range.is_some() || !islands.is_empty();
        for island in islands {
            if !self.is_inside(island) {
                continue;
            }
            let parent = self.dom().parent(island).unwrap_or(self.root);
            if self.selection.0.node() == island {
                let previous = self.dom().node(island).prev_sibling();
                self.set_caret(previous.map_or(Spot::In(parent), Spot::After));
            }
            self.edits.remove(island);
            self.prune_block(parent, self.selection.0.node());
        }
        deletes
    }

    /// What a deletion of the selection takes. A block that is not editable
    /// at an end of the selection is in it: the paragraphs at its sides are
    /// joined (Chromium, measured), if no other such block that is not
    /// selected is between them. (Chromium deletes nothing then: a departure.)
    fn deletion(&self) -> Deletion {
        let (start, end) = self.range();
        let (view, dom) = (self.view(), self.dom());
        let mut islands = view.islands_between(start, end);
        let raw = view.raw_paragraph_at(start);
        let from = Some(&raw)
            .filter(|raw| !raw.exists() && !islands.is_empty())
            .and_then(|raw| view.previous_paragraph(raw))
            .filter(|before| {
                !before.is_rule()
                    && view
                        .islands_between(before.end_point(dom), start)
                        .is_empty()
            })
            .map(|paragraph| Place {
                at: paragraph.text.len(),
                paragraph,
            })
            .or_else(|| view.place(start));
        let raw = view.raw_paragraph_at(end);
        // After the last selected paragraph.
        let trailing = if raw.exists() {
            Vec::new()
        } else {
            let last = view.previous_paragraph(&raw).map(|p| p.end_point(dom));
            let last = last.filter(|&b| dom.compare_boundaries(b, start) == Ordering::Greater);
            view.islands_between(last.unwrap_or(start), end)
        };
        let after = if trailing.is_empty() {
            None
        } else {
            view.next_paragraph(&raw)
        };
        let to = after
            .filter(|after| {
                !after.is_rule()
                    && view
                        .islands_between(end, after.start_boundary(dom))
                        .is_empty()
            })
            .map(|paragraph| Place { paragraph, at: 0 })
            .or_else(|| view.place_of_end(end));
        islands.extend(trailing);
        Deletion { from, to, islands }
    }

    /// Deletes the content between two places and joins their paragraphs.
    /// The caret goes where it was; [`Cx::typing`] keeps the look of the
    /// first deleted character if its elements went.
    pub(crate) fn delete_places(&mut self, from: &Place, to: &Place) {
        let first = from.paragraph.boundary_after(self.dom(), from.at);
        let mut wrappers = self.wrappers_of(first.node);
        if self.replacing
            && let Some(link) = self.link_around(first.node, to)
        {
            // Text that replaces the text of a link stays in the link.
            wrappers.insert(0, link);
        }
        let same = from.start(self.dom()) == to.start(self.dom());
        if same {
            self.delete_in_paragraph(&from.paragraph, from.at, to.at);
        } else {
            self.delete_across(from, to);
        }
        // The elements around the first deleted character, if they are not
        // around the caret now.
        let caret = self.selection.0.boundary(self.dom()).node;
        self.typing = Typing::default();
        if !wrappers.is_empty() && self.wrappers_of(caret).len() < wrappers.len() {
            let kept = self.wrappers_of(caret);
            if wrappers.starts_with(&kept) {
                self.typing.wrappers = wrappers.into_iter().skip(kept.len()).collect();
            }
        }
    }

    /// The link around `node`, if the end `to` is in it too.
    fn link_around(&self, node: NodeId, to: &Place) -> Option<(String, Vec<Attribute>)> {
        let end = to.boundary(self.dom()).node;
        let link = self
            .inline_chain(node)
            .into_iter()
            .find(|&n| self.view().is_named(n, "a"))?;
        let element = self.dom().element(link)?;
        self.dom()
            .ancestors(end)
            .any(|a| a == link)
            .then(|| ("a".to_owned(), element.attributes().to_vec()))
    }

    /// Deletes the text `from..to` of `paragraph`, the objects in it and the
    /// inline elements that lose their content. A paragraph without text
    /// gets a `<br>` if nothing else holds its line.
    fn delete_in_paragraph(&mut self, paragraph: &Paragraph, from: usize, to: usize) {
        let whole = from == 0 && to == paragraph.text.len();
        let dom = self.dom();
        let before = paragraph.boundary(dom, from);
        let mut caret = Spot::of(dom, before);
        let rest = paragraph.boundary_after(dom, to);
        let rest = Spot::of(dom, rest);
        // The bytes from the preserved line break on, if the line gets empty.
        let mut after_break = None;
        if whole {
            if let Some(br) = paragraph.br() {
                caret = Spot::Before(br);
            } else if let Break::Newline(node, at) = paragraph.end {
                let len = self.dom().char_data(node).map_or(at, str::len);
                after_break = Some(len - at);
            } else if let Some(last) = paragraph.pieces.last() {
                let top = self.top_of_line(last.node);
                if let Some(br) = self.edits.element("br") {
                    self.edits.insert_after(top, br);
                    caret = Spot::Before(br);
                }
            }
        } else if from == 0 {
            caret = rest;
        }
        self.harden_space_after(paragraph, from, to);
        self.delete_pieces(paragraph, from, to, &mut caret);
        if !self.is_inside(caret.node()) {
            // The elements around the deleted text went too.
            caret = Self::spot_before(paragraph, from).unwrap_or(Spot::In(paragraph.block));
        }
        if let (Some(rest), Break::Newline(node, _)) = (after_break, paragraph.end) {
            // The preserved line break holds the line.
            let len = self.dom().char_data(node).map_or(0, str::len);
            caret = Spot::Text(node, len.saturating_sub(rest));
        }
        self.set_caret(caret);
    }

    /// The space after the deleted text `from..to`, if it is in another node:
    /// it becomes a no-break space where it would collapse, at the start of
    /// the line or after another space (in one node, [`Cx::splice`] does it).
    fn harden_space_after(&mut self, paragraph: &Paragraph, from: usize, to: usize) {
        let left = paragraph.text.get(..from).unwrap_or_default();
        if !(left.is_empty() || left.ends_with(' ')) {
            return;
        }
        let next = paragraph.pieces.iter().find(|p| p.at + p.len > to);
        if let Some(p) = next.filter(|p| p.at == to && p.kind == Kind::Text)
            && paragraph.text.get(to..).is_some_and(|t| t.starts_with(' '))
            && self.view().white_space(p.node).0
        {
            self.edits.replace_text(p.node, p.offset, 1, "\u{a0}");
        }
    }

    /// Removes the text and the objects of the pieces in `from..to`. `caret`
    /// follows if it is in a node that changes.
    fn delete_pieces(&mut self, paragraph: &Paragraph, from: usize, to: usize, caret: &mut Spot) {
        // The bytes to delete of each node, with the white space that
        // collapsed between them.
        let mut cuts: Vec<(NodeId, Kind, usize, usize)> = Vec::new();
        for p in &paragraph.pieces {
            let (start, end) = (p.at.max(from), (p.at + p.len).min(to));
            if start >= end {
                continue;
            }
            let (a, b) = (p.offset + start - p.at, p.offset + end - p.at);
            match cuts.last_mut() {
                Some(last) if last.0 == p.node => last.3 = b,
                _ => cuts.push((p.node, p.kind, a, b)),
            }
        }
        let block = paragraph.block;
        for (node, kind, a, b) in cuts {
            if kind != Kind::Text {
                let parent = self.dom().parent(node);
                self.edits.remove(node);
                if let Some(parent) = parent.filter(|&p| self.view().is_inline(p)) {
                    self.prune(parent, block);
                }
                continue;
            }
            let len = self.dom().char_data(node).map_or(0, str::len);
            let left = spaces_at(paragraph, node, from, false);
            let right = spaces_at(paragraph, node, to, true);
            // What is left of the node: nothing but hidden white space goes.
            if (a == 0 || self.is_blank(node, 0, a) && left == 0)
                && (b == len || self.is_blank(node, b, len) && right == 0)
            {
                let parent = self.dom().parent(node);
                self.edits.remove(node);
                if let Some(parent) = parent.filter(|&p| self.view().is_inline(p)) {
                    self.prune(parent, block);
                }
                continue;
            }
            let (_, end) = self.splice(node, (a, b), "", (left, right));
            if let Spot::Text(n, offset) = caret
                && *n == node
            {
                *offset = end;
            }
        }
    }

    /// True if the bytes `from..to` of a text node are white space that
    /// collapses.
    fn is_blank(&self, node: NodeId, from: usize, to: usize) -> bool {
        let text = self.dom().char_data(node).and_then(|t| t.get(from..to));
        text.is_some_and(|text| self.view().is_blank(node, text))
    }

    /// Deletes from a place in one paragraph to a place in a later one, and
    /// puts the rest of the later one after the first place. Paragraphs of
    /// one block (lines between `<br>` or preserved line breaks) stay where
    /// they are: what is between the two places goes.
    fn delete_across(&mut self, from: &Place, to: &Place) {
        let (first, last) = (&from.paragraph, &to.paragraph);
        let dom = self.dom();
        let finish = last.boundary_after(dom, to.at);
        if dom.char_data(finish.node).is_some()
            && let Some(begin) = [
                first.boundary(dom, from.at),
                first.boundary_after(dom, from.at),
            ]
            .into_iter()
            .find(|b| b.node == finish.node)
        {
            let range = (begin.offset as usize, finish.offset as usize);
            self.delete_lines_of_text(from, to, finish.node, range);
            return;
        }
        let joins = self.can_join(first, last);
        let (start_block, end_block) = (first.block, last.block);
        let moves = joins && start_block != end_block;
        let (start, outside) = self.points_before(from, end_block);
        // What stays where it is can be in the inline elements of `start`.
        let point = if moves { outside } else { start };
        let cut = if moves { self.cut_off(last) } else { None };
        let caret = self.cut_rest(from);
        let stop = self.cut_head(to, moves, cut);
        self.remove_between(start, stop, end_block);
        if !joins {
            // Cells keep their content apart.
            self.hold_open(end_block);
            self.finish_join(point, from, caret);
            return;
        }
        let rest = if moves {
            self.move_rest(to, start_block, point)
        } else {
            Vec::new()
        };
        if let Some(br) = last.br() {
            let holds_nothing = from.at > 0 || to.at < last.text.len();
            if moves || holds_nothing && self.is_last_break(br) {
                let parent = self.dom().parent(br);
                self.edits.remove(br);
                if let Some(parent) = parent {
                    self.prune(parent, end_block);
                }
            }
        }
        if moves {
            self.separate_from_next(rest.last().map_or(point, |&last| Point {
                previous: Some(last),
                ..point
            }));
            self.prune_block(end_block, point.parent);
        }
        self.finish_join(point, from, caret);
        let after_text = from.at > 0 || self.line_start(first).is_some();
        if let Some(&node) = rest.first().filter(|_| after_text) {
            self.join_with_previous(node);
        }
    }

    /// [`Cx::delete_across`] for lines of one text node: deletes its bytes
    /// `range`.
    fn delete_lines_of_text(
        &mut self,
        from: &Place,
        to: &Place,
        node: NodeId,
        range: (usize, usize),
    ) {
        let last = &to.paragraph;
        let before = Self::spot_before(&from.paragraph, from.at);
        let empties = before.is_none() && to.at == last.text.len();
        let mut holder = None;
        if empties && last.end == Break::Edge {
            holder = self.edits.element("br");
            if let Some(br) = holder {
                self.edits.insert_after(self.top_of_line(node), br);
            }
        }
        let left = spaces_at(&from.paragraph, node, from.at, false);
        let right = spaces_at(last, node, to.at, true);
        let (_, end) = self.splice(node, range, "", (left, right));
        let here = Spot::Text(node, end);
        let caret = match (before, last.end) {
            (Some(Spot::Text(n, _)), _) if n == node => here,
            (Some(spot), _) => spot,
            (None, Break::Br(br)) if empties => Spot::Before(br),
            (None, Break::Newline(n, at)) if empties && n != node => Spot::Text(n, at),
            (None, _) => holder.map_or(here, Spot::Before),
        };
        self.set_caret(caret);
        if self.is_vacant(node) {
            let parent = self.dom().parent(node);
            self.edits.remove(node);
            if let Some(parent) = parent.filter(|&p| self.view().is_inline(p)) {
                self.prune(parent, last.block);
            }
        }
    }

    /// The outermost inline element around `node` that nothing follows in it
    /// (or `node` itself): what follows can be another paragraph, because
    /// inline elements can contain blocks.
    fn top_of_line(&self, node: NodeId) -> NodeId {
        let mut top = node;
        while let Some(parent) = self.dom().parent(top)
            && self.view().is_inline(parent)
            && !self.is_followed(top)
        {
            top = parent;
        }
        top
    }

    /// The end of the content of the paragraph before offset `at`.
    fn spot_before(paragraph: &Paragraph, at: usize) -> Option<Spot> {
        let p = paragraph.pieces.iter().rev().find(|p| p.at < at)?;
        Some(match p.kind {
            Kind::Text => Spot::Text(p.node, p.offset + (at - p.at).min(p.len)),
            _ => Spot::After(p.node),
        })
    }

    /// The preserved line break before a paragraph: its text node, and the
    /// offset after it.
    fn line_start(&self, paragraph: &Paragraph) -> Option<(NodeId, usize)> {
        let start = paragraph.start_boundary(self.dom());
        self.dom().char_data(start.node)?;
        Some((start.node, start.offset as usize)).filter(|s| s.1 > 0)
    }

    /// Where a deletion from `from` starts: the place right after what
    /// stays, and the place for the rest of the joined paragraph, outside of
    /// the inline elements (but not of one that contains `end_block`).
    fn points_before(&self, from: &Place, end_block: NodeId) -> (Point, Point) {
        let dom = self.dom();
        let paragraph = &from.paragraph;
        let parent_of = |node: NodeId| dom.parent(node).unwrap_or(paragraph.block);
        let after = |node: NodeId| Point {
            parent: parent_of(node),
            previous: Some(node),
        };
        let leaves = |parent: NodeId| {
            self.view().is_inline(parent)
                && parent != end_block
                && !dom.ancestors(end_block).any(|a| a == parent)
        };
        let blank_before = |node: NodeId| {
            std::iter::successors(dom.node(node).prev_sibling(), |&n| {
                dom.node(n).prev_sibling()
            })
            .all(|n| self.is_vacant(n))
        };
        let stays = match Self::spot_before(&from.paragraph, from.at) {
            Some(Spot::Text(node, _) | Spot::After(node)) => Some(node),
            _ => self.line_start(paragraph).map(|s| s.0),
        };
        let start = if let Some(node) = stays {
            after(node)
        } else {
            let first = paragraph.pieces.first().map(|p| p.node);
            let first = first.or(match paragraph.end {
                Break::Br(node) | Break::Newline(node, _) => Some(node),
                Break::Edge => None,
            });
            let begin = Spot::of(dom, paragraph.start_boundary(dom));
            match first.map_or(begin, Spot::Before) {
                Spot::Text(mut node, _) | Spot::Before(mut node) => {
                    while leaves(parent_of(node)) && blank_before(node) {
                        node = parent_of(node);
                    }
                    Point {
                        parent: parent_of(node),
                        previous: dom.node(node).prev_sibling(),
                    }
                }
                Spot::After(node) => after(node),
                Spot::In(node) => Point {
                    parent: node,
                    previous: None,
                },
            }
        };
        let mut point = start;
        while leaves(point.parent) {
            point = after(point.parent);
        }
        (start, point)
    }

    /// Cuts `line`, which will move, off from the lines after it in its
    /// block: a text node and inline elements that contain both are split,
    /// and a preserved line break at its end goes. Returns the node after
    /// that line break.
    fn cut_off(&mut self, line: &Paragraph) -> Option<NodeId> {
        let leaf = match line.end {
            Break::Newline(node, at) => {
                if self.dom().char_data(node).map_or(0, str::len) > at + 1 {
                    self.edits.split_text(node, at + 1);
                }
                node
            }
            Break::Br(br) => br,
            Break::Edge => line.pieces.last()?.node,
        };
        let top = self.top_inline(leaf);
        let mut node = leaf;
        let mut followed = false;
        while node != top && !followed {
            followed = self.is_followed(node);
            node = self.dom().parent(node).unwrap_or(top);
        }
        if followed {
            self.split_inlines(Spot::After(leaf), line.block);
        }
        let Break::Newline(node, at) = line.end else {
            return None;
        };
        let next = self.next_in(node, line.block);
        self.edits.replace_text(node, at, 1, "");
        if self.is_vacant(node) {
            let parent = self.dom().parent(node);
            self.edits.remove(node);
            if let Some(parent) = parent {
                self.prune(parent, line.block);
            }
        }
        next
    }

    /// Deletes what follows `from` in the text node before it. Returns the
    /// place of the caret.
    fn cut_rest(&mut self, from: &Place) -> Spot {
        let paragraph = &from.paragraph;
        match Self::spot_before(&from.paragraph, from.at) {
            Some(Spot::Text(node, at)) => {
                let len = self.dom().char_data(node).map_or(at, str::len);
                if at == len {
                    return Spot::Text(node, at);
                }
                let left = spaces_at(paragraph, node, from.at, false);
                let (_, end) = self.splice(node, (at, len), "", (left, 0));
                Spot::Text(node, end)
            }
            Some(spot) => spot,
            None => {
                if let Some((node, at)) = self.line_start(paragraph) {
                    let len = self.dom().char_data(node).map_or(at, str::len);
                    self.edits.replace_text(node, at, len - at, "");
                }
                let dom = self.dom();
                Spot::of(dom, paragraph.boundary(dom, 0))
            }
        }
    }

    /// Deletes what is before `to` in the text node after it. Returns the
    /// place where the deletion ends: a parent, and the child before which it
    /// is (not an index: the deletion moves it). `next` is the result of
    /// [`Cx::cut_off`], if that ran.
    fn cut_head(
        &mut self,
        to: &Place,
        is_cut_off: bool,
        next: Option<NodeId>,
    ) -> (NodeId, Option<NodeId>) {
        let line = &to.paragraph;
        let place = |cx: &Self, node: Option<NodeId>| {
            let parent = node.and_then(|n| cx.dom().parent(n));
            (parent.unwrap_or(line.block), node)
        };
        if let Some(p) = line.pieces.iter().find(|p| p.at + p.len > to.at) {
            let end = p.offset + to.at.saturating_sub(p.at);
            if p.kind == Kind::Text && end > 0 {
                let right = spaces_at(line, p.node, to.at, true);
                self.splice(p.node, (0, end), "", (0, right));
            }
            return place(self, Some(p.node));
        }
        match line.end {
            Break::Br(br) => place(self, Some(br)),
            Break::Newline(..) if is_cut_off => place(self, next),
            Break::Newline(node, at) => {
                self.edits.replace_text(node, 0, at, "");
                place(self, Some(node))
            }
            Break::Edge => {
                if let Some(p) = line.pieces.last() {
                    return place(self, self.next_in(p.node, line.block));
                }
                let dom = self.dom();
                let finish = line.boundary(dom, 0);
                if dom.char_data(finish.node).is_some() {
                    place(self, Some(finish.node))
                } else {
                    (finish.node, child_at(dom, finish))
                }
            }
        }
    }

    /// Puts what is left of the paragraph of `to` at `point`. Returns the
    /// moved nodes.
    fn move_rest(&mut self, to: &Place, start_block: NodeId, mut point: Point) -> Vec<NodeId> {
        let line = &to.paragraph;
        let mut moved = Vec::new();
        let (Some(first), Some(last)) = (
            line.pieces.iter().find(|p| p.at + p.len > to.at),
            line.pieces.last(),
        ) else {
            return moved;
        };
        let top = self.top_inline(first.node);
        if self.dom().ancestors(start_block).any(|a| a == top) {
            // The element around both paragraphs stays with the first.
            self.split_inlines(Spot::Before(first.node), line.block);
        }
        let end = self.top_inline(last.node);
        let mut next = Some(self.top_inline(first.node));
        while let Some(node) = next {
            next = self.dom().node(node).next_sibling().filter(|_| node != end);
            let node = self.keep_look(node, start_block);
            let before = point.next(self.dom());
            self.edits.insert(point.parent, node, before);
            point.previous = Some(node);
            moved.push(node);
        }
        moved
    }

    /// True if nothing but the end of the block follows `br`.
    fn is_last_break(&self, br: NodeId) -> bool {
        !self
            .view()
            .raw_paragraph_at(around(self.dom(), br, true))
            .exists()
    }

    /// Removes every node between `point` and the place in `holder` before its
    /// child `before` (at its end without), except the elements that contain
    /// that place. The cells of a table that contains an end of the
    /// range stay, without their content.
    fn remove_between(
        &mut self,
        point: Point,
        (holder, before): (NodeId, Option<NodeId>),
        end_block: NodeId,
    ) {
        let tables: Vec<NodeId> = [point.parent, end_block]
            .into_iter()
            .flat_map(|n| {
                let view = self.view();
                std::iter::once(n)
                    .chain(self.dom().ancestors(n))
                    .take_while(|&a| a != self.root)
                    .filter(|&a| view.is_named(a, "table"))
                    .collect::<Vec<_>>()
            })
            .collect();
        // The nodes that contain the stop stay.
        let open: Vec<NodeId> = std::iter::once(holder)
            .chain(self.dom().ancestors(holder))
            .collect();
        let stop = before.or_else(|| self.after(holder));
        let mut current = point.next(self.dom()).or_else(|| self.after(point.parent));
        while let Some(node) = current {
            if Some(node) == stop {
                return;
            }
            let contains_stop = open.contains(&node);
            let part = self.is_table_part(node) && self.in_one_of(node, &tables);
            if contains_stop || part {
                if part && !contains_stop && self.cell_of(node) == Some(node) {
                    let next = self.after(node);
                    while let Some(child) = self.dom().node(node).first_child() {
                        self.edits.remove(child);
                    }
                    self.hold_open(node);
                    current = next;
                    continue;
                }
                current = self
                    .dom()
                    .node(node)
                    .first_child()
                    .or_else(|| self.after(node));
                continue;
            }
            let next = self.after(node);
            self.edits.remove(node);
            current = next;
        }
    }

    fn in_one_of(&self, node: NodeId, tables: &[NodeId]) -> bool {
        !tables.is_empty() && self.dom().ancestors(node).any(|a| tables.contains(&a))
    }

    fn is_table_part(&self, node: NodeId) -> bool {
        let view = self.view();
        [
            "tr", "td", "th", "tbody", "thead", "tfoot", "caption", "colgroup", "col",
        ]
        .iter()
        .any(|name| view.is_named(node, name))
    }

    /// The node after `node` in tree order, without its descendants, if it
    /// is in `block` too.
    fn next_in(&self, node: NodeId, block: NodeId) -> Option<NodeId> {
        std::iter::once(node)
            .chain(self.dom().ancestors(node))
            .take_while(|&n| n != block)
            .find_map(|n| self.dom().node(n).next_sibling())
    }

    /// The node after `node` in tree order, without its descendants.
    pub(crate) fn after(&self, node: NodeId) -> Option<NodeId> {
        let mut current = node;
        while current != self.root {
            if let Some(next) = self.dom().node(current).next_sibling() {
                return Some(next);
            }
            current = self.dom().parent(current)?;
        }
        None
    }

    /// Gives a block without content a `<br>`, so that it keeps a line.
    pub(crate) fn hold_open(&mut self, block: NodeId) -> Option<NodeId> {
        if !self.is_vacant(block) {
            return None;
        }
        let br = self.edits.element("br")?;
        self.edits.insert(block, br, None);
        Some(br)
    }

    /// Puts a `<br>` at `point` if text of the same block follows it that was
    /// on its own line.
    fn separate_from_next(&mut self, point: Point) {
        let mut parent = point.parent;
        let mut next = point.next(self.dom());
        loop {
            let Some(n) = next else {
                if parent == self.root || !self.view().is_inline(parent) {
                    return;
                }
                next = self.dom().node(parent).next_sibling();
                parent = self.dom().parent(parent).unwrap_or(self.root);
                continue;
            };
            if !self.is_vacant(n) {
                match self.view().kind(n) {
                    Kind::Block | Kind::Rule | Kind::Island | Kind::Br => return,
                    Kind::Inline => {
                        // Its first content decides.
                        parent = n;
                        next = self.dom().node(n).first_child();
                        continue;
                    }
                    _ => break,
                }
            }
            next = self.dom().node(n).next_sibling();
        }
        if let Some(br) = self.edits.element("br") {
            let next = point.next(self.dom());
            self.edits.insert(point.parent, br, next);
        }
    }

    /// Removes `block` and the blocks around it that have no content left,
    /// up to a table cell or a block that contains `kept`.
    pub(crate) fn prune_block(&mut self, block: NodeId, kept: NodeId) {
        let mut current = block;
        while current != self.root
            && current != kept
            && !self.is_table_part(current)
            && !self.dom().ancestors(kept).any(|a| a == current)
            && let Some(parent) = self.dom().parent(current)
            && self.is_vacant(current)
        {
            self.edits.remove(current);
            current = parent;
        }
    }

    /// The end of a join: an empty paragraph gets its `<br>`, and the caret
    /// goes to its place.
    fn finish_join(&mut self, point: Point, from: &Place, caret: Spot) {
        let mut caret = caret;
        if from.at == 0 {
            let here = point.boundary(self.dom());
            let paragraph = self.view().raw_paragraph_at(here);
            if paragraph.is_empty() && paragraph.end == Break::Edge {
                if let Some(br) = self.edits.element("br") {
                    let next = point.next(self.dom());
                    self.edits.insert(point.parent, br, next);
                    caret = Spot::Before(br);
                }
            } else {
                // Not always its start: a deleted rule had content before it.
                let at = paragraph.offset_of(self.dom(), here);
                caret = Spot::of(self.dom(), paragraph.boundary(self.dom(), at));
            }
        }
        self.set_caret(caret);
    }
}

/// A place among the children of an element: after `previous`, or at the
/// start without. The deletions move nodes, so the node before the place stays put
/// while the node after it changes; [`flow::Gap`](super::flow) names the place by the
/// node after it, which suits a walk that does not change the tree.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Point {
    pub(crate) parent: NodeId,
    pub(crate) previous: Option<NodeId>,
}

impl Point {
    pub(crate) fn next(self, dom: &Document) -> Option<NodeId> {
        match self.previous {
            Some(previous) => dom.node(previous).next_sibling(),
            None => dom.node(self.parent).first_child(),
        }
    }

    fn boundary(self, dom: &Document) -> Boundary {
        match self.previous {
            Some(previous) => around(dom, previous, true),
            None => Boundary::new(self.parent, 0),
        }
    }
}

/// The start of what Backspace deletes before `at`: a grapheme cluster, but
/// only the last combining mark of a letter (Chromium, measured).
fn backspace_start(text: &str, at: usize) -> Option<usize> {
    let start = crate::edit::previous_grapheme(text, at)?;
    let cluster = text.get(start..at)?;
    let whole = cluster.chars().any(|c| {
        matches!(c,
            '\u{200d}' | '\u{fe0f}' | '\u{20e3}' | '\r'
            | '\u{1f1e6}'..='\u{1f1ff}'
            | '\u{1f3fb}'..='\u{1f3ff}'
            | '\u{e0020}'..='\u{e007f}'
            | OBJECT)
    });
    if whole {
        return Some(start);
    }
    cluster.char_indices().next_back().map(|(i, _)| start + i)
}

/// The `<hr>` that is the paragraph.
fn rule_of(paragraph: &Paragraph) -> Option<NodeId> {
    let rule = paragraph.pieces.first().filter(|_| paragraph.is_rule())?;
    Some(rule.node)
}
