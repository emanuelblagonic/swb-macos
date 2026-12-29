//! Inserting text, line breaks and paragraphs at the caret.
//!
//! <https://w3c.github.io/editing/docs/execCommand/#the-inserttext-command>
//! and `the-insertparagraph-command`; where Chromium differs, its behaviour
//! (measured; the cases are in `crates/engine/tests/editing/`).

use swb_dom::NodeId;

use super::cx::{Cx, Spot, Typing, spaces_at};
use super::flow::{Break, Kind, Place, around};

impl Cx<'_> {
    /// Inserts typed or pasted text in place of the selection; a line break
    /// in it starts a new paragraph (a line in plain text). An empty text
    /// deletes the selection.
    pub(crate) fn insert_text(&mut self, text: &str) {
        self.replacing = !text.is_empty();
        let replaces = self.delete_selection();
        self.replacing = false;
        if text.is_empty() {
            // No text: the style of the next text is gone (measured).
            self.typing = Typing::default();
            return;
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut lines = text.split('\n');
        if let Some(first) = lines.next() {
            self.insert_line(first, replaces);
        }
        for line in lines {
            self.insert_paragraph();
            self.insert_line(line, false);
        }
    }

    /// Inserts text without line breaks at the caret; `replaces`: in place of
    /// a selection.
    fn insert_line(&mut self, text: &str, replaces: bool) {
        if text.is_empty() {
            return;
        }
        let typing = std::mem::take(&mut self.typing);
        let Some(place) = self.caret() else {
            // A host without text.
            if let Some(node) = self.edits.text(text) {
                let spot = self.selection.0;
                let around = match spot {
                    Spot::Text(node, _) | Spot::In(node) => Some(node),
                    Spot::Before(node) | Spot::After(node) => self.dom().parent(node),
                };
                let closed = around.and_then(|n| self.view().outermost_closed(n));
                self.insert_at(closed.map_or(spot, Spot::Before), node);
                self.typed(node, (0, text.len()), text, typing);
            }
            return;
        };
        let start = place.boundary(self.dom());
        let is_text = self.dom().char_data(start.node).is_some();
        let outside = self.outside_of_link(&place);
        if is_text && outside.is_none() && typing.wrappers.is_empty() {
            let (node, offset) = (start.node, start.offset as usize);
            if !replaces
                && place.is_empty_line()
                && let Break::Newline(node, at) = place.paragraph.end
                && self.view().next_paragraph(&place.paragraph).is_none()
            {
                // The line break only held the empty line open.
                self.edits.replace_text(node, at, 1, "");
            }
            let left = spaces_at(&place.paragraph, node, place.at, false);
            let right = spaces_at(&place.paragraph, node, place.at, true);
            let typed = self.splice(node, (offset, offset), text, (left, right));
            self.typed(node, typed, text, typing);
            return;
        }
        // A new text node: next to an object, in an empty line, next to a
        // link, or in new elements.
        let holder = if place.paragraph.is_empty() {
            place.paragraph.br()
        } else {
            None
        };
        let holder = holder.filter(|&br| self.holds_line(br));
        if let Some(br) = holder.filter(|_| typing.wrappers.is_empty())
            && let Some(before) = self.dom().node(br).prev_sibling()
            && let Some(data) = self.dom().char_data(before)
            && data.ends_with('\n')
            && self.view().white_space(before).1
        {
            // The line after a preserved line break: in the same node.
            let len = data.len();
            self.edits.remove(br);
            let typed = self.splice(before, (len, len), text, (0, 0));
            self.typed(before, typed, text, typing);
            return;
        }
        let Some(node) = self.edits.text(text) else {
            return;
        };
        match outside {
            Some(spot) => self.insert_at(spot, node),
            None => self.insert_at(Spot::of(self.dom(), start), node),
        }
        if let Some(br) = holder {
            self.edits.remove(br);
        }
        self.typed(node, (0, text.len()), text, typing);
    }

    /// Puts `node` at `spot`; a text node there is split.
    pub(crate) fn insert_at(&mut self, spot: Spot, node: NodeId) {
        match spot {
            Spot::Text(text, offset) => {
                let len = self.dom().char_data(text).map_or(0, str::len);
                if offset == 0 {
                    self.edits.insert_before(text, node);
                } else if offset >= len || self.edits.split_text(text, offset).is_some() {
                    self.edits.insert_after(text, node);
                }
            }
            Spot::Before(next) => self.edits.insert_before(next, node),
            Spot::After(previous) => self.edits.insert_after(previous, node),
            Spot::In(parent) => {
                let next = self.dom().node(parent).first_child();
                self.edits.insert(parent, node, next);
            }
        }
    }

    /// The typed text is in `node` at the bytes `start..end`: gives it the
    /// style of `typing` and puts the caret after it.
    fn typed(
        &mut self,
        node: NodeId,
        (start, mut end): (usize, usize),
        text: &str,
        typing: Typing,
    ) {
        for (name, attrs) in typing.wrappers.into_iter().rev() {
            // The innermost wrapper first.
            if let Some(wrapper) = self.edits.element(&name) {
                for attr in attrs {
                    self.edits
                        .set_attr(wrapper, &attr.name.local, Some(&attr.value));
                }
                let top = self.wrapped_top(node);
                self.edits.wrap(top, top, wrapper);
            }
        }
        // The white space of a new node, now that it is in its place.
        if start == 0 && self.dom().char_data(node).map(str::len) == Some(text.len()) {
            (_, end) = self.splice(node, (0, text.len()), text, (0, 0));
        }
        self.selection = (Spot::Text(node, start), Spot::Text(node, end));
        for change in &typing.changes {
            self.apply_style(change);
        }
        // After the styles: they can wrap the text in a new element.
        self.typed_from.get_or_insert(self.selection.0);
        self.selection.0 = self.selection.1;
    }

    /// The outermost element made around `node` by [`Cx::typed`] so far:
    /// the elements that have only `node` in them and no style yet.
    fn wrapped_top(&self, node: NodeId) -> NodeId {
        let mut top = node;
        while let Some(parent) = self.dom().parent(top) {
            let made = self.styles.is_some_and(|s| s.get(parent).is_none())
                && self.view().is_inline(parent)
                && self.dom().child_count(parent) == 1;
            if !made {
                break;
            }
            top = parent;
        }
        top
    }

    /// At the start or the end of a link, text goes outside of it: the place
    /// there.
    fn outside_of_link(&self, place: &Place) -> Option<Spot> {
        let view = self.view();
        let node = place.boundary(self.dom()).node;
        let link = self
            .inline_chain(node)
            .into_iter()
            .find(|&n| view.is_named(n, "a"))?;
        let inside = |node: NodeId| self.dom().ancestors(node).any(|a| a == link);
        let before = place
            .paragraph
            .pieces
            .iter()
            .rev()
            .find(|p| p.at < place.at);
        let after = place
            .paragraph
            .pieces
            .iter()
            .find(|p| p.at + p.len > place.at);
        // The link can have other lines before and after this one.
        match (before, after) {
            (_, None) if !self.goes_on(place, link, true) => Some(Spot::After(link)),
            (_, Some(p)) if !inside(p.node) => Some(Spot::After(link)),
            (None, _) if !self.goes_on(place, link, false) => Some(Spot::Before(link)),
            (Some(p), _) if !inside(p.node) => Some(Spot::Before(link)),
            _ => None,
        }
    }

    /// True if something in `link` shows after the line of `place` (or before
    /// `place`), which is at the end (or the start) of its line.
    fn goes_on(&self, place: &Place, link: NodeId, after: bool) -> bool {
        let b = place.boundary(self.dom());
        let mut node = b.node;
        if let Some(text) = self.dom().char_data(node) {
            let at = b.offset as usize;
            let rest = if after {
                let rest = text.get(at..).unwrap_or_default();
                match place.paragraph.end {
                    Break::Newline(n, _) if n == node => rest.strip_prefix('\n').unwrap_or(rest),
                    _ => rest,
                }
            } else {
                text.get(..at).unwrap_or_default()
            };
            if !rest.is_empty() && !self.view().is_blank(node, rest) {
                return true;
            }
        } else if let Spot::Before(n) | Spot::After(n) = Spot::of(self.dom(), b) {
            node = n;
        }
        if after
            && let Some(br) = place.paragraph.br()
            && self.dom().ancestors(br).any(|a| a == link)
        {
            node = br;
        }
        std::iter::once(node)
            .chain(self.dom().ancestors(node))
            .take_while(|&n| n != link && n != self.root)
            .any(|n| self.is_beside(n, after))
    }

    /// True if `br` only holds an empty line open: nothing of its block
    /// follows it.
    pub(crate) fn holds_line(&self, br: NodeId) -> bool {
        let next = self.view().raw_paragraph_at(around(self.dom(), br, true));
        !next.exists() && next.br() != Some(br)
    }

    /// Splits the text of the caret and returns the spot between the parts:
    /// the white space at both sides stays visible.
    fn split_at_caret(&mut self, place: &Place, hard_left: bool) -> Spot {
        let b = place.boundary(self.dom());
        let len = self.dom().char_data(b.node).map(str::len);
        let Some(len) = len else {
            return Spot::of(self.dom(), b);
        };
        let offset = b.offset as usize;
        let node = b.node;
        let right = spaces_at(&place.paragraph, node, place.at, true);
        let left = spaces_at(&place.paragraph, node, place.at, false);
        if offset < len && offset > 0 {
            let Some(rest) = self.edits.split_text(node, offset) else {
                return Spot::Text(node, offset);
            };
            self.splice(rest, (0, 0), "", (0, right));
            if hard_left {
                self.splice(node, (offset, offset), "", (left, 0));
            }
            if self.dom().char_data(rest).is_some_and(str::is_empty) {
                self.edits.remove(rest);
            }
            return Spot::After(node);
        }
        if offset == 0 {
            Spot::Before(node)
        } else {
            if hard_left {
                self.splice(node, (offset, offset), "", (left, 0));
            }
            Spot::After(node)
        }
    }

    /// Inserts a `<br>` (in plain text a line break character) at the caret
    /// in place of the selection.
    pub(crate) fn insert_line_break(&mut self) {
        self.delete_selection();
        if self.plain {
            self.insert_newline();
            return;
        }
        let Some(place) = self.caret() else {
            // An empty host: the line, and one that holds the caret.
            self.break_empty_host();
            return;
        };
        let Some(br) = self.edits.element("br") else {
            return;
        };
        if place.paragraph.is_rule() {
            let spot = Spot::of(self.dom(), place.boundary(self.dom()));
            self.insert_at(spot, br);
            self.set_caret(Spot::After(br));
            return;
        }
        let ends = place.at_end() && place.paragraph.end == Break::Edge;
        let spot = if place.is_empty_line() {
            place
                .paragraph
                .br()
                .map_or_else(|| self.split_at_caret(&place, false), Spot::Before)
        } else {
            self.split_at_caret(&place, false)
        };
        self.insert_at(spot, br);
        let wraps = place.paragraph.is_empty() && place.paragraph.br().is_none();
        if ends || wraps {
            // The `<br>` ends the line; the new line needs its own.
            if let Some(holder) = self.edits.element("br") {
                self.edits.insert_after(br, holder);
                self.set_caret(Spot::Before(holder));
                return;
            }
        }
        self.caret_after_break(br);
    }

    /// Puts the caret at the start of the line after `br`.
    fn caret_after_break(&mut self, br: NodeId) {
        let next = self.view().raw_paragraph_at(around(self.dom(), br, true));
        let b = next.boundary(self.dom(), 0);
        let spot = Spot::of(self.dom(), b);
        self.set_caret(spot);
    }

    /// The child of the host after the caret, for a host without a paragraph:
    /// it can have blocks that are not editable.
    fn child_after_caret(&self) -> Option<NodeId> {
        let spot = self.selection.0;
        let top = std::iter::once(spot.node())
            .chain(self.dom().ancestors(spot.node()))
            .find(|&n| self.dom().parent(n) == Some(self.root))
            .filter(|_| spot.node() != self.root);
        match top {
            Some(top) if spot == Spot::Before(top) => Some(top),
            Some(top) => self.dom().node(top).next_sibling(),
            None => self.dom().node(self.root).first_child(),
        }
    }

    /// Shift+Enter in a host without content: two `<br>`, the caret before
    /// the second.
    fn break_empty_host(&mut self) {
        if let (Some(br), Some(holder)) = (self.edits.element("br"), self.edits.element("br")) {
            let next = self.child_after_caret();
            self.edits.insert(self.root, br, next);
            self.edits.insert_after(br, holder);
            self.set_caret(Spot::Before(holder));
        }
    }

    /// Inserts a line break character: at the end of the text two, because
    /// the last one shows no line.
    fn insert_newline(&mut self) {
        let place = self.caret();
        let ends = place
            .as_ref()
            .is_none_or(|p| p.at_end() && p.paragraph.end == Break::Edge);
        let spot = match &place {
            Some(place) => Spot::of(self.dom(), place.boundary(self.dom())),
            None => Spot::In(self.root),
        };
        let text = if ends { "\n\n" } else { "\n" };
        match spot {
            Spot::Text(node, offset) => {
                self.edits.replace_text(node, offset, 0, text);
                self.set_caret(Spot::Text(node, offset + 1));
            }
            spot => {
                if let Some(node) = self.edits.text(text) {
                    self.insert_at(spot, node);
                    self.set_caret(Spot::Text(node, 1));
                }
            }
        }
    }

    /// Splits the paragraph at the caret (Enter). In an empty list item it
    /// leaves the list; where a paragraph cannot be split (`<pre>`, a table
    /// cell, plain text) it is a line break.
    pub(crate) fn insert_paragraph(&mut self) {
        self.delete_selection();
        if self.plain {
            self.insert_newline();
            return;
        }
        let Some(place) = self.caret() else {
            self.split_empty_host();
            return;
        };
        let block = place.paragraph.block;
        let view = self.view();
        let keeps = ["pre", "td", "th", "caption", "summary", "legend"]
            .iter()
            .any(|name| view.is_named(block, name));
        if keeps || !view.is_block(block) {
            self.insert_line_break();
            return;
        }
        let typing = self.typing_after_split(&place);
        if place.paragraph.is_rule() {
            self.new_paragraph_at_rule(&place);
        } else if block == self.root {
            self.split_bare_text(&place);
        } else {
            let target = self.split_target(block);
            if place.paragraph.is_empty()
                && self.view().is_named(target, "li")
                && self.is_empty_item(target)
            {
                self.leave_list(target);
            } else {
                self.split_block(&place, target);
            }
        }
        self.typing = typing;
    }

    /// The style that the text of a new paragraph gets: that of the caret.
    fn typing_after_split(&self, place: &Place) -> Typing {
        let mut typing = self.typing.clone();
        if place.at_end() && typing.wrappers.is_empty() {
            let node = place.boundary(self.dom()).node;
            typing.wrappers = self.wrappers_of(node);
        }
        typing
    }

    /// The element that Enter in `block` splits: the list item around it,
    /// or `block` itself.
    fn split_target(&self, block: NodeId) -> NodeId {
        let view = self.view();
        std::iter::once(block)
            .chain(self.dom().ancestors(block))
            .take_while(|&n| n != self.root && !view.is_named(n, "table"))
            .find(|&n| ["li", "dt", "dd"].iter().any(|name| view.is_named(n, name)))
            .unwrap_or(block)
    }

    /// True if a list item has no content but the empty line of the caret.
    fn is_empty_item(&self, item: NodeId) -> bool {
        self.dom()
            .descendants(item)
            .skip(1)
            .all(|n| match self.view().kind(n) {
                Kind::Br => self.holds_line(n),
                Kind::Text => self
                    .dom()
                    .char_data(n)
                    .is_some_and(|t| t.chars().all(swb_dom::is_html_whitespace)),
                Kind::Skip | Kind::Inline => true,
                Kind::Block => ["p", "div"]
                    .iter()
                    .any(|name| self.view().is_named(n, name)),
                _ => false,
            })
    }

    /// A new block with a `<br>`.
    pub(crate) fn empty_block(&mut self, name: &str) -> Option<(NodeId, NodeId)> {
        let block = self.edits.element(name)?;
        let br = self.edits.element("br")?;
        self.edits.insert(block, br, None);
        Some((block, br))
    }

    /// Enter in a host without content: two empty paragraphs.
    fn split_empty_host(&mut self) {
        let next = self.child_after_caret();
        let separator = self.separator;
        for _ in 0..2 {
            if let Some((block, br)) = self.empty_block(separator) {
                self.edits.insert(self.root, block, next);
                self.set_caret(Spot::Before(br));
            }
        }
    }

    fn new_paragraph_at_rule(&mut self, place: &Place) {
        let Some(rule) = place.paragraph.pieces.first().map(|p| p.node) else {
            return;
        };
        let separator = self.separator;
        if let Some((block, br)) = self.empty_block(separator) {
            if place.at == 0 {
                self.edits.insert_before(rule, block);
            } else {
                self.edits.insert_after(rule, block);
                self.set_caret(Spot::Before(br));
            }
        }
    }

    /// Enter in text that is directly in the host: the text after the caret,
    /// up to the next block, goes into a new paragraph.
    fn split_bare_text(&mut self, place: &Place) {
        let separator = self.separator;
        if place.at_start() && !place.paragraph.is_empty() {
            // An empty paragraph comes before the text.
            let first = place
                .paragraph
                .pieces
                .first()
                .map(|p| self.top_inline(p.node));
            if let (Some(first), Some((block, _))) = (first, self.empty_block(separator)) {
                self.edits.insert_before(first, block);
                let caret = Spot::of(self.dom(), place.boundary(self.dom()));
                self.set_caret(caret);
            }
            return;
        }
        let spot = match place.paragraph.br() {
            Some(br) if place.paragraph.is_empty() => Spot::Before(br),
            _ => self.split_at_caret(place, true),
        };
        let Some(paragraph) = self.edits.element(separator) else {
            return;
        };
        let holder = place
            .paragraph
            .br()
            .filter(|&br| place.at_end() && self.holds_line(br));
        let next = self.split_inlines(spot, self.root);
        self.edits.insert(self.root, paragraph, next);
        let mut next = next;
        while let Some(node) = next {
            next = self.dom().node(node).next_sibling();
            if matches!(
                self.view().kind(node),
                Kind::Block | Kind::Rule | Kind::Island
            ) {
                break;
            }
            self.edits.insert(paragraph, node, None);
        }
        if place.paragraph.is_empty() {
            // The line of the caret stays, as an empty paragraph.
            let previous = self.dom().node(paragraph).prev_sibling();
            if let Some((empty, _)) = self.empty_block(separator) {
                self.edits.insert_before(paragraph, empty);
            }
            let _ = previous;
        }
        let _ = holder;
        self.open_line(paragraph);
    }

    /// Splits the inline elements around `spot` up to `top` (which stays
    /// whole): returns the child of `top` after the split.
    pub(crate) fn split_inlines(&mut self, spot: Spot, top: NodeId) -> Option<NodeId> {
        let (mut parent, mut next) = match spot {
            Spot::Text(node, offset) => {
                let len = self.dom().char_data(node).map_or(0, str::len);
                let parent = self.dom().parent(node)?;
                if offset == 0 {
                    (parent, Some(node))
                } else if offset >= len {
                    (parent, self.dom().node(node).next_sibling())
                } else {
                    (parent, self.edits.split_text(node, offset))
                }
            }
            Spot::Before(node) => (self.dom().parent(node)?, Some(node)),
            Spot::After(node) => (
                self.dom().parent(node)?,
                self.dom().node(node).next_sibling(),
            ),
            Spot::In(node) => (node, self.dom().node(node).first_child()),
        };
        while parent != top && parent != self.root {
            let grand = self.dom().parent(parent)?;
            let first = self.dom().node(parent).first_child();
            next = match next {
                None => self.dom().node(parent).next_sibling(),
                Some(node) if first == Some(node) => Some(parent),
                Some(node) => self.edits.split_short(parent, node),
            };
            parent = grand;
        }
        next
    }

    /// Splits `target` (a block) at the caret: at its end, a new block of
    /// the same type follows it (after a heading a paragraph); at its start,
    /// an empty one comes before it.
    fn split_block(&mut self, place: &Place, target: NodeId) {
        let block = place.paragraph.block;
        let inside = |cx: &Self, node: NodeId| {
            node == target || cx.dom().ancestors(node).any(|a| a == target)
        };
        let view = self.view();
        let more_after = view
            .next_paragraph(&place.paragraph)
            .is_some_and(|p| inside(self, p.block));
        let more_before = view
            .previous_paragraph(&place.paragraph)
            .is_some_and(|p| inside(self, p.block));
        if place.at_end() && !more_after {
            if let Some((new, br)) = self.empty_copy(block, target) {
                self.edits.insert_after(target, new);
                if place.paragraph.is_empty() && place.paragraph.br().is_none() {
                    self.hold_open(block);
                }
                self.set_caret(Spot::Before(br));
            }
            return;
        }
        if place.at_start() && !more_before && !place.paragraph.is_empty() {
            let caret = Spot::of(self.dom(), place.boundary(self.dom()));
            if let Some((new, _)) = self.empty_copy_of(block, target, false) {
                self.edits.insert_before(target, new);
            }
            self.set_caret(caret);
            return;
        }
        let spot = match place.paragraph.br() {
            Some(br) if place.paragraph.is_empty() => Spot::Before(br),
            _ => self.split_at_caret(place, true),
        };
        let Some(next) = self.split_through(spot, target) else {
            return;
        };
        // The left part ends with the line of the caret, if that is empty.
        if place.at_start()
            && let Some(last) = self.view_of(target).edge_paragraph(true)
            && last.br().is_some_and(|br| self.holds_only(br, target))
            && let Some(br) = self.edits.element("br")
            && let Some(old) = last.br()
        {
            self.edits.insert_after(old, br);
        } else {
            self.hold_open(target);
        }
        self.open_line(next);
    }

    /// True if `br` is the last visible content of `block`.
    fn holds_only(&self, br: NodeId, block: NodeId) -> bool {
        let next = self.view().raw_paragraph_at(around(self.dom(), br, true));
        !next.exists() && self.dom().ancestors(br).any(|a| a == block)
    }

    fn view_of(&self, root: NodeId) -> super::flow::View<'_> {
        super::flow::View {
            root,
            ..self.view()
        }
    }

    /// Splits every element around `spot` up to `target`, `target` included.
    /// Returns the copy of `target` after the split.
    pub(crate) fn split_through(&mut self, spot: Spot, target: NodeId) -> Option<NodeId> {
        let mut parent = match spot {
            Spot::Text(node, _) | Spot::Before(node) | Spot::After(node) => {
                self.dom().parent(node)?
            }
            Spot::In(node) => node,
        };
        // The inline elements first, then each block.
        let mut block = parent;
        while block != target && self.view().is_inline(block) {
            block = self.dom().parent(block)?;
        }
        let mut next = self.split_inlines(spot, block);
        parent = block;
        loop {
            let copy = self.edits.split_element(parent, next)?;
            if parent == target {
                return Some(copy);
            }
            next = Some(copy);
            parent = self.dom().parent(parent)?;
        }
    }

    /// Makes the first line of a block that a split made visible, and puts
    /// the caret in it.
    fn open_line(&mut self, block: NodeId) {
        // The innermost first block.
        let mut inner = block;
        while let Some(child) = self.first_content(inner)
            && self.view().kind(child) == Kind::Block
            && !["ul", "ol", "dl", "table"]
                .iter()
                .any(|name| self.view().is_named(child, name))
        {
            inner = child;
        }
        let first = self.first_content(inner);
        let missing = first
            .is_none_or(|n| matches!(self.view().kind(n), Kind::Block | Kind::Rule | Kind::Island))
            || !self.view().raw_paragraph_at(around_start(inner)).exists();
        if missing && let Some(br) = self.edits.element("br") {
            let next = self.dom().node(inner).first_child();
            self.edits.insert(inner, br, next);
            self.set_caret(Spot::Before(br));
            return;
        }
        let start = around_start(inner);
        let paragraph = self.view().raw_paragraph_at(start);
        let b = paragraph.boundary(self.dom(), 0);
        let spot = Spot::of(self.dom(), b);
        self.set_caret(spot);
    }

    /// The first child of `node` that shows something.
    fn first_content(&self, node: NodeId) -> Option<NodeId> {
        self.dom()
            .children(node)
            .find(|&n| self.view().kind(n) == Kind::Block || !self.is_vacant(n))
    }

    /// An empty copy of the blocks from `target` down to `block` with a
    /// `<br>` in the innermost. A heading becomes a paragraph.
    fn empty_copy(&mut self, block: NodeId, target: NodeId) -> Option<(NodeId, NodeId)> {
        self.empty_copy_of(block, target, true)
    }

    fn empty_copy_of(
        &mut self,
        block: NodeId,
        target: NodeId,
        end: bool,
    ) -> Option<(NodeId, NodeId)> {
        let br = self.edits.element("br")?;
        let mut inner = br;
        let mut current = block;
        loop {
            let heading = end
                && current == block
                && ["h1", "h2", "h3", "h4", "h5", "h6"]
                    .iter()
                    .any(|name| self.view().is_named(current, name));
            let copy = if heading {
                let separator = self.separator;
                self.edits.element(separator)?
            } else {
                self.edits.clone_shallow(current)?
            };
            self.edits.insert(copy, inner, None);
            inner = copy;
            if current == target {
                return Some((copy, br));
            }
            current = self.dom().parent(current)?;
        }
    }

    /// Enter in an empty list item: the item leaves its list. In a nested
    /// list that ends its item it becomes an item of the outer list, else a
    /// paragraph.
    pub(crate) fn leave_list(&mut self, item: NodeId) {
        let Some(list) = self.dom().parent(item) else {
            return;
        };
        let view = self.view();
        let outer = self.dom().parent(list).filter(|_| list != self.root);
        if !["ul", "ol", "menu", "dir"]
            .iter()
            .any(|name| view.is_named(list, name))
        {
            return;
        }
        let Some(outer) = outer else {
            return;
        };
        // With content after the nested list, the line stays in the item.
        let followed = self.is_followed(list);
        let nested_in_item = view.is_named(outer, "li") && outer != self.root && !followed;
        let nested_in_list = ["ul", "ol"].iter().any(|name| view.is_named(outer, name));
        // The items after it.
        let next = self.dom().node(item).next_sibling();
        let first = !self
            .dom()
            .children(list)
            .take_while(|&n| n != item)
            .any(|n| !self.is_vacant(n) || self.view().is_named(n, "li"));
        let last = std::iter::successors(next, |&n| self.dom().node(n).next_sibling())
            .all(|n| self.is_vacant(n) && !self.view().is_named(n, "li"));
        let rest = if last || first {
            None
        } else {
            self.edits.split_element(list, next)
        };
        if nested_in_item || nested_in_list {
            let place = if nested_in_item { outer } else { list };
            if first && !last && nested_in_item {
                // The rest of the list goes with the item.
                self.edits.insert_after(place, item);
                self.edits.insert(item, list, None);
            } else {
                self.edits.insert_after(place, item);
                if let Some(rest) = rest {
                    if nested_in_item {
                        self.edits.insert(item, rest, None);
                    } else {
                        self.edits.insert_after(item, rest);
                    }
                }
                if first && last {
                    self.edits.remove(list);
                }
            }
            self.open_line(item);
            return;
        }
        let separator = self.separator;
        let Some((paragraph, br)) = self.empty_block(separator) else {
            return;
        };
        if first && !last {
            self.edits.insert_before(list, paragraph);
        } else {
            self.edits.insert_after(list, paragraph);
        }
        self.edits.remove(item);
        if first && last {
            self.edits.remove(list);
        }
        self.set_caret(Spot::Before(br));
    }
}

fn around_start(node: NodeId) -> swb_dom::Boundary {
    swb_dom::Boundary::new(node, 0)
}

impl Place {
    /// True on a line without text.
    pub(crate) fn is_empty_line(&self) -> bool {
        self.paragraph.is_empty()
    }
}
