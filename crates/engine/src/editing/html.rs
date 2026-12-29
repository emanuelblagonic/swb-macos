//! Inserting HTML at the caret: `insertHTML`, `insertImage`,
//! `insertHorizontalRule` and pasted HTML.
//!
//! The parts of the fragment that are only text join the paragraphs at the
//! caret, the blocks in it come between them (Chromium, measured).
//! <https://w3c.github.io/editing/docs/execCommand/#the-inserthtml-command>

use swb_dom::NodeId;

use super::cx::{Cx, Spot};
use super::flow::{Kind, Place};

/// A run of top nodes of the fragment.
#[derive(Clone, Debug)]
enum Segment {
    /// Text and inline elements.
    Inline(Vec<NodeId>),
    Block(NodeId),
}

impl Cx<'_> {
    /// Inserts the children of `fragment` in place of the selection; the
    /// caret goes after them.
    pub(crate) fn insert_fragment(&mut self, fragment: NodeId) {
        self.delete_selection();
        if self.plain {
            let text = self.text_of(fragment);
            if !text.is_empty() {
                self.insert_text(&text);
            }
            return;
        }
        let nodes: Vec<NodeId> = self.dom().children(fragment).collect();
        let segments = self.segments(&nodes);
        let caret = self.caret();
        self.typing = super::cx::Typing::default();
        match segments.as_slice() {
            [] => {}
            [Segment::Inline(nodes)] => self.insert_inline(nodes, caret.as_ref()),
            _ => self.insert_segments(segments, caret),
        }
    }

    /// The text of a fragment, a line for each block.
    pub(crate) fn text_of(&self, fragment: NodeId) -> String {
        let view = super::flow::View {
            root: fragment,
            styles: None,
            copies: None,
            ..self.view()
        };
        let mut lines = Vec::new();
        let mut next = view.edge_paragraph(false);
        while let Some(paragraph) = next {
            lines.push(paragraph.text.replace(super::flow::OBJECT, ""));
            next = view.next_paragraph(&paragraph);
        }
        lines.join("\n")
    }

    fn segments(&self, nodes: &[NodeId]) -> Vec<Segment> {
        let view = self.view();
        let is_block = |n: NodeId| matches!(view.kind(n), Kind::Block | Kind::Rule | Kind::Island);
        let blocks = nodes.iter().any(|&n| is_block(n));
        let mut out: Vec<Segment> = Vec::new();
        for &node in nodes {
            if is_block(node) {
                out.push(Segment::Block(node));
            } else if blocks && self.is_vacant(node) && view.kind(node) == Kind::Text {
                // White space between blocks.
                if let Some(Segment::Inline(run)) = out.last_mut() {
                    run.push(node);
                }
            } else if let Some(Segment::Inline(run)) = out.last_mut() {
                run.push(node);
            } else {
                out.push(Segment::Inline(vec![node]));
            }
        }
        out
    }

    /// The spot after `node`: at the end of its text.
    fn end_of(&self, node: NodeId) -> Spot {
        let view = self.view();
        let mut node = node;
        while matches!(view.kind(node), Kind::Inline | Kind::Block) {
            let last = std::iter::successors(self.dom().node(node).last_child(), |&n| {
                self.dom().node(n).prev_sibling()
            })
            .find(|&n| view.kind(n) == Kind::Block || !self.is_vacant(n));
            match last {
                Some(last) => node = last,
                None => return Spot::In(node),
            }
        }
        match self.dom().char_data(node) {
            Some(text) if view.kind(node) == Kind::Text => {
                let (collapses, breaks) = view.white_space(node);
                let hides = |c: char| swb_dom::is_html_whitespace(c) && !(breaks && c == '\n');
                let len = if collapses && view.block_of(node) != self.root {
                    text.trim_end_matches(hides).len()
                } else {
                    text.len()
                };
                Spot::Text(node, if len == 0 { text.len() } else { len })
            }
            _ if view.kind(node) == Kind::Br && self.holds_line(node) => Spot::Before(node),
            _ => Spot::After(node),
        }
    }

    fn insert_inline(&mut self, nodes: &[NodeId], caret: Option<&Place>) {
        // Only text: it joins the text at the caret.
        if let [node] = nodes
            && let Some(text) = self.dom().char_data(*node).map(str::to_owned)
            && self.view().kind(*node) == Kind::Text
            && let Some(place) = caret
            && let Spot::Text(at, offset) = Spot::of(self.dom(), place.boundary(self.dom()))
        {
            self.edits.replace_text(at, offset, 0, &text);
            self.set_caret(Spot::Text(at, offset + text.len()));
            return;
        }
        let holder = caret
            .filter(|p| p.paragraph.is_empty())
            .and_then(|p| p.paragraph.br())
            .filter(|&br| self.holds_line(br));
        let mut spot = match &caret {
            Some(place) => Spot::of(self.dom(), place.boundary(self.dom())),
            None => Spot::In(self.root),
        };
        let mut last = None;
        let mut nodes = nodes;
        // The first text joins the text at the caret (measured).
        if let [first, rest @ ..] = nodes
            && !rest.is_empty()
            && let Some(text) = self.dom().char_data(*first).map(str::to_owned)
            && self.view().kind(*first) == Kind::Text
            && let Spot::Text(at, offset) = spot
        {
            self.edits.replace_text(at, offset, 0, &text);
            spot = Spot::Text(at, offset + text.len());
            nodes = rest;
        }
        for &node in nodes {
            self.insert_at(spot, node);
            if self.dom().parent(node).is_some() {
                spot = Spot::After(node);
                if self.view().kind(node) != Kind::Skip {
                    last = Some(node);
                }
            }
        }
        if let Some(last) = last {
            if let Some(br) = holder {
                self.edits.remove(br);
            }
            let end = match self.dom().char_data(last) {
                Some(text) => Spot::Text(last, text.len()),
                None => self.end_of(last),
            };
            self.set_caret(end);
        }
    }

    /// True if the content of `block` can join a paragraph: a `<p>` or a
    /// `<div>` with only text, or a block of the type of `like`.
    fn joins(&self, segment: &Segment, like: NodeId) -> bool {
        match segment {
            Segment::Inline(_) => true,
            Segment::Block(block) => {
                let same = self.dom().element(*block).map(|e| &e.name)
                    == self.dom().element(like).map(|e| &e.name);
                let plain =
                    self.view().is_named(*block, "p") || self.view().is_named(*block, "div");
                (plain || same)
                    && self.view().kind(*block) == Kind::Block
                    && !self.dom().children(*block).any(|c| {
                        matches!(self.view().kind(c), Kind::Block | Kind::Rule | Kind::Island)
                    })
            }
        }
    }

    /// The items of a fragment that is one list, for a caret in a list.
    fn as_items(&self, segments: &[Segment]) -> Option<Vec<Segment>> {
        let [Segment::Block(list)] = segments else {
            return None;
        };
        let view = self.view();
        if !view.is_named(*list, "ul") && !view.is_named(*list, "ol") {
            return None;
        }
        let children: Vec<NodeId> = self
            .dom()
            .children(*list)
            .filter(|&n| self.dom().element(n).is_some())
            .collect();
        children
            .iter()
            .all(|&n| view.is_named(n, "li"))
            .then(|| children.into_iter().map(Segment::Block).collect())
    }

    /// Puts the nodes of `segment` before `next` in `parent`.
    fn place_segment(&mut self, segment: &Segment, parent: NodeId, next: Option<NodeId>) {
        match segment {
            Segment::Inline(nodes) => {
                for &node in nodes {
                    self.edits.insert(parent, node, next);
                }
            }
            Segment::Block(block) => self.edits.insert(parent, *block, next),
        }
    }

    /// Moves the content of `segment` into `parent` before `next`.
    fn pour(&mut self, segment: &Segment, parent: NodeId, next: Option<NodeId>) {
        match segment {
            Segment::Inline(_) => self.place_segment(segment, parent, next),
            Segment::Block(block) => {
                let children: Vec<NodeId> = self.dom().children(*block).collect();
                for child in children {
                    self.edits.insert(parent, child, next);
                }
            }
        }
    }

    fn last_of(&self, segment: &Segment) -> Option<Spot> {
        let node = match segment {
            Segment::Inline(nodes) => nodes
                .iter()
                .rev()
                .copied()
                .find(|&n| !self.is_vacant(n))
                .or(nodes.last().copied())?,
            Segment::Block(block) => *block,
        };
        if self.view().kind(node) == Kind::Block
            && let Some(cell) = self.last_cell(node)
        {
            return Some(self.end_of(cell));
        }
        Some(self.end_of(node))
    }

    fn last_cell(&self, node: NodeId) -> Option<NodeId> {
        self.view()
            .is_named(node, "table")
            .then(|| {
                self.dom()
                    .descendants(node)
                    .filter(|&n| self.view().is_named(n, "td") || self.view().is_named(n, "th"))
                    .last()
            })
            .flatten()
    }

    fn insert_segments(&mut self, segments: Vec<Segment>, caret: Option<Place>) {
        let Some(place) = caret else {
            let next = self.dom().node(self.root).first_child();
            let end = segments.last().and_then(|s| self.last_of(s));
            for segment in &segments {
                self.place_segment(segment, self.root, next);
            }
            if let Some(end) = end {
                self.set_caret(end);
            }
            return;
        };
        let mut segments = segments;
        let mut target = place.paragraph.block;
        if let Some((item, _)) = self.item_of(target)
            && let Some(items) = self.as_items(&segments)
        {
            target = item;
            segments = items;
        }
        let fixed = |cx: &Self, block: NodeId| {
            block == cx.root
                || ["td", "th", "caption", "li", "dt", "dd"]
                    .iter()
                    .any(|name| cx.view().is_named(block, name))
        };
        // Items go between the parts of an item.
        let into_list = matches!(segments.first(), Some(Segment::Block(b)) if self.view().is_named(*b, "li"))
            && self.view().is_named(target, "li");
        if place.paragraph.is_rule() || (fixed(self, target) && !into_list) {
            self.insert_blocks_into(&segments, &place);
            return;
        }
        if place.paragraph.is_empty() {
            // The blocks take the place of the empty paragraph.
            let end = segments.last().and_then(|s| self.last_of(s));
            let parent = self.dom().parent(target).unwrap_or(self.root);
            for segment in &segments {
                self.place_segment(segment, parent, Some(target));
            }
            self.edits.remove(target);
            if let Some(end) = end {
                self.set_caret(end);
            }
            return;
        }
        self.insert_between(segments, &place, target);
    }

    /// Splits the paragraph of the caret (its block is `target`) and puts
    /// the segments between the parts.
    fn insert_between(&mut self, mut segments: Vec<Segment>, place: &Place, target: NodeId) {
        let spot = Spot::of(self.dom(), place.boundary(self.dom()));
        let Some(right) = self.split_through(spot, target) else {
            return;
        };
        let left = target;
        let mut end = None;
        let mut only = false;
        let items = self.view().is_named(target, "li")
            && segments
                .iter()
                .all(|s| matches!(s, Segment::Block(b) if self.view().is_named(*b, "li")));
        // Where text can come next to text of the same paragraph.
        let mut joints: Vec<NodeId> = Vec::new();
        joints.extend(self.dom().node(right).first_child());
        if !items && !place.at_start() && segments.first().is_some_and(|s| self.joins(s, left)) {
            let first = segments.remove(0);
            end = self.last_of(&first);
            let poured = match &first {
                Segment::Inline(nodes) => nodes.first().copied(),
                Segment::Block(block) => self.dom().node(*block).first_child(),
            };
            if let Some(node) = poured {
                joints.insert(0, node);
            }
            self.pour(&first, left, None);
            only = segments.is_empty();
        }
        if only {
            // One paragraph: the parts come together again.
            let first = self.dom().node(right).first_child();
            self.edits.move_children(right, first, left);
            self.edits.remove(right);
        } else {
            let parent = self.dom().parent(right).unwrap_or(self.root);
            let last = segments.pop();
            for segment in &segments {
                self.place_segment(segment, parent, Some(right));
            }
            if let Some(last) = last {
                end = self.last_of(&last);
                match &last {
                    Segment::Block(block)
                        if !items && self.joins(&last, right) && !place.at_end() =>
                    {
                        self.edits.insert(parent, *block, Some(right));
                        let first = self.dom().node(right).first_child();
                        self.edits.move_children(right, first, *block);
                        self.edits.remove(right);
                    }
                    Segment::Block(_) => self.place_segment(&last, parent, Some(right)),
                    Segment::Inline(_) => {
                        let first = self.dom().node(right).first_child();
                        self.pour(&last, right, first);
                    }
                }
            }
            if self.dom().parent(right).is_some() && self.is_vacant(right) {
                self.edits.remove(right);
            }
            if self.is_vacant(left) {
                self.edits.remove(left);
            }
        }
        if let Some(end) = end {
            self.set_caret(end);
        }
        for node in joints {
            if self.dom().parent(node).is_some() {
                self.join_with_previous(node);
            }
        }
    }

    /// Puts the segments into the block of the caret, which stays: the
    /// host, a list item, a table cell.
    fn insert_blocks_into(&mut self, segments: &[Segment], place: &Place) {
        let block = place.paragraph.block;
        let holder = place.paragraph.br().filter(|_| place.paragraph.is_empty());
        let spot = match holder {
            Some(br) => Spot::Before(br),
            None => Spot::of(self.dom(), place.boundary(self.dom())),
        };
        let next = self.split_inlines(spot, block);
        let end = segments.last().and_then(|s| self.last_of(s));
        let count = segments.len();
        for (i, segment) in segments.iter().enumerate() {
            let first = i == 0 && !place.at_start();
            if first && self.joins(segment, block) {
                self.pour(segment, block, next);
            } else {
                self.place_segment(segment, block, next);
            }
            // The text after the caret joins the last paragraph.
            if i + 1 == count
                && i > 0
                && let Segment::Block(last) = segment
                && self.joins(segment, block)
            {
                let mut following = next.filter(|_| holder.is_none());
                while let Some(node) = following {
                    following = self.dom().node(node).next_sibling();
                    let kind = self.view().kind(node);
                    if matches!(kind, Kind::Block | Kind::Rule | Kind::Island) {
                        break;
                    }
                    if kind == Kind::Br {
                        self.edits.remove(node);
                        break;
                    }
                    self.edits.insert(*last, node, None);
                }
            }
        }
        if let Some(br) = holder {
            self.edits.remove(br);
        }
        if let Some(end) = end {
            self.set_caret(end);
        }
    }
}
