//! The commands for whole paragraphs: `formatBlock`, lists, indentation and
//! alignment.
//!
//! <https://w3c.github.io/editing/docs/execCommand/#block-formatting-command-definitions>
//! with the elements that Chromium makes (measured). Where Chromium makes
//! invalid trees (a list item in a list item, a heading around a list) or
//! joins paragraphs, the result here is the valid one (ADR 0073).

use swb_dom::NodeId;
use swb_style::TextAlign;
use swb_style::cssom::StyleDeclarations;

use super::cx::{Cx, Spot};
use super::flow::{Kind, Paragraph};

/// The style of the element that `indent` makes (Chromium).
const INDENT_STYLE: &str = "margin: 0 0 0 40px; border: none; padding: 0px;";

/// The most paragraphs that one command changes.
const MAX_PARAGRAPHS: usize = 100_000;

/// The elements that `formatBlock` makes.
pub(crate) fn format_block_name(value: &str) -> Option<&'static str> {
    let name = value.trim();
    let name = name
        .strip_prefix('<')
        .and_then(|n| n.strip_suffix('>'))
        .unwrap_or(name)
        .to_ascii_lowercase();
    [
        "address",
        "article",
        "aside",
        "blockquote",
        "dd",
        "div",
        "dl",
        "dt",
        "footer",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "header",
        "hgroup",
        "main",
        "nav",
        "p",
        "pre",
        "section",
    ]
    .into_iter()
    .find(|n| *n == name)
}

/// The paragraph of a command: siblings in a block.
#[derive(Clone, Copy, Debug)]
struct Lines {
    parent: NodeId,
    first: NodeId,
    last: NodeId,
}

impl Cx<'_> {
    /// The paragraphs of the selection. An empty host gets a line first.
    pub(crate) fn selected_paragraphs(&mut self) -> Vec<Paragraph> {
        if self.caret().is_none() {
            let next = self.dom().node(self.root).first_child();
            if let Some(br) = self.edits.element("br") {
                self.edits.insert(self.root, br, next);
                self.set_caret(Spot::Before(br));
            }
        }
        self.paragraphs()
    }

    /// The paragraphs of the selection.
    pub(crate) fn paragraphs(&self) -> Vec<Paragraph> {
        let (from, to) = match self.selected() {
            Some((from, to)) => (from.paragraph, Some(to.start(self.dom()))),
            None => match self.caret() {
                Some(place) => (place.paragraph, None),
                None => return Vec::new(),
            },
        };
        let Some(to) = to else {
            return vec![from];
        };
        let is_before = |p: &Paragraph| {
            let start = p.start_boundary(self.dom());
            self.dom().compare_boundaries(start, to).is_lt()
        };
        // The place of a paragraph costs a walk over its siblings: only a
        // few are compared with the end, then the last one is searched.
        let view = self.view();
        let mut out = vec![from];
        while let Some(last) = out.last()
            && out.len() < MAX_PARAGRAPHS
            && (!out.len().is_power_of_two() || is_before(last))
            && let Some(next) = view.next_paragraph(last)
        {
            out.push(next);
        }
        let before = out.partition_point(is_before);
        out.truncate(before + 1);
        out
    }

    /// Splits the inline elements at the ends of a paragraph, so that its
    /// nodes (with its `<br>`) are siblings of their own in its block.
    fn lines_of(&mut self, paragraph: &Paragraph) -> Option<Lines> {
        let block = paragraph.block;
        let end = if let Some(br) = paragraph.br() {
            Spot::After(br)
        } else {
            let last = paragraph.pieces.last()?;
            match last.kind {
                Kind::Text => Spot::Text(last.node, last.offset + last.len),
                _ => Spot::After(last.node),
            }
        };
        let start = match paragraph.pieces.first() {
            Some(p) if p.kind == Kind::Text => Spot::Text(p.node, p.offset),
            Some(p) => Spot::Before(p.node),
            None => Spot::Before(paragraph.br()?),
        };
        // White space that collapses at the ends stays with the text.
        let widen = |cx: &Self, spot: Spot, end: bool| match spot {
            Spot::Text(node, offset) => {
                let text = cx.dom().char_data(node).unwrap_or_default();
                let part = if end {
                    text.get(offset..)
                } else {
                    text.get(..offset)
                };
                let blank = part.is_some_and(|t| cx.view().is_blank(node, t));
                match (blank, end) {
                    (true, true) => Spot::Text(node, text.len()),
                    (true, false) => Spot::Text(node, 0),
                    _ => spot,
                }
            }
            spot => spot,
        };
        let end = widen(self, end, true);
        let start = widen(self, start, false);
        let after = self.split_inlines(end, block);
        let first = self.split_inlines(start, block)?;
        let last = match after {
            Some(after) => self.dom().node(after).prev_sibling()?,
            None => self.dom().node(block).last_child()?,
        };
        Some(Lines {
            parent: block,
            first,
            last,
        })
    }

    /// True if `lines` is all that its block shows.
    fn fills_block(&self, lines: &Lines) -> bool {
        let dom = self.dom();
        let blank = |start: Option<NodeId>, forward: bool| {
            let mut next = start;
            while let Some(node) = next {
                if !self.is_vacant(node) {
                    return false;
                }
                next = if forward {
                    dom.node(node).next_sibling()
                } else {
                    dom.node(node).prev_sibling()
                };
            }
            true
        };
        blank(dom.node(lines.first).prev_sibling(), false)
            && blank(dom.node(lines.last).next_sibling(), true)
    }

    fn named_any(&self, node: NodeId, names: &[&str]) -> bool {
        names.iter().any(|name| self.view().is_named(node, name))
    }

    /// A block that a command may replace or wrap: not the host, a table
    /// cell or a list item.
    fn is_plain_block(&self, block: NodeId) -> bool {
        block != self.root
            && !self.named_any(
                block,
                &["td", "th", "caption", "li", "dt", "dd", "summary", "legend"],
            )
    }

    /// Removes the `<br>` at the end of `lines` if other text holds the
    /// line: in a block of its own it is not needed.
    fn drop_break(&mut self, lines: &Lines, paragraph: &Paragraph) -> Option<Lines> {
        let Some(br) = paragraph.br().filter(|_| !paragraph.is_empty()) else {
            return Some(*lines);
        };
        if lines.last == br {
            let last = self.dom().node(br).prev_sibling()?;
            self.edits.remove(br);
            return Some(Lines { last, ..*lines });
        }
        self.edits.remove(br);
        Some(*lines)
    }

    /// `formatBlock`: each paragraph of the selection gets the element
    /// `name`.
    pub(crate) fn format_block(&mut self, name: &str) {
        let mut open: Option<NodeId> = None;
        for paragraph in self.selected_paragraphs() {
            if paragraph.is_rule() {
                open = None;
                continue;
            }
            let block = paragraph.block;
            let Some(lines) = self.lines_of(&paragraph) else {
                continue;
            };
            if self.is_plain_block(block) && self.fills_block(&lines) {
                if !self.view().is_named(block, name) && open != Some(block) {
                    self.edits.rename(block, name, false);
                }
                open = None;
                continue;
            }
            // Text without a block of its own: the lines share one.
            if let Some(wrapper) = open
                && self.dom().node(lines.first).prev_sibling() == Some(wrapper)
            {
                self.join_line(wrapper);
                self.append(wrapper, &lines);
                self.trim_last_break(wrapper);
                continue;
            }
            let Some(wrapper) = self.edits.element(name) else {
                return;
            };
            self.edits.wrap(lines.first, lines.last, wrapper);
            self.trim_last_break(wrapper);
            open = Some(wrapper);
        }
    }

    fn append(&mut self, parent: NodeId, lines: &Lines) {
        let mut next = Some(lines.first);
        while let Some(node) = next {
            next = self.dom().node(node).next_sibling();
            self.edits.insert(parent, node, None);
            if node == lines.last {
                return;
            }
        }
    }

    /// Puts a `<br>` at the end of `block`, for a further line in it.
    fn join_line(&mut self, block: NodeId) {
        if let Some(br) = self.edits.element("br") {
            self.edits.insert(block, br, None);
        }
    }

    /// Removes the `<br>` at the end of `block` if text is before it.
    fn trim_last_break(&mut self, block: NodeId) {
        if let Some(last) = self.dom().node(block).last_child()
            && self.view().kind(last) == Kind::Br
            && let Some(previous) = self.dom().node(last).prev_sibling()
            && !self.is_vacant(previous)
            && self.view().kind(previous) != Kind::Br
        {
            self.edits.remove(last);
        }
    }

    /// The list item around `node`, with its list.
    pub(crate) fn item_of(&self, node: NodeId) -> Option<(NodeId, NodeId)> {
        let view = self.view();
        let item = std::iter::once(node)
            .chain(self.dom().ancestors(node))
            .take_while(|&n| n != self.root && !self.named_any(n, &["td", "th"]))
            .find(|&n| view.is_named(n, "li"))?;
        let list = self.dom().parent(item)?;
        (list != self.root && self.named_any(list, &["ul", "ol"])).then_some((item, list))
    }

    /// `insertUnorderedList` and `insertOrderedList`: makes a list of the
    /// paragraphs; if they are all in such a list, they leave it.
    pub(crate) fn toggle_list(&mut self, name: &str) {
        let paragraphs = self.selected_paragraphs();
        let all = paragraphs.iter().all(|p| {
            self.item_of(p.block)
                .is_some_and(|(_, list)| self.view().is_named(list, name))
        });
        let mut done: Option<NodeId> = None;
        let mut made: Option<NodeId> = None;
        for paragraph in &paragraphs {
            if let Some((item, list)) = self.item_of(paragraph.block) {
                if done == Some(item) {
                    continue;
                }
                done = Some(item);
                if all {
                    self.leave_item(item);
                } else if !self.view().is_named(list, name) {
                    made = self.change_list(item, list, name, made);
                } else {
                    made = Some(list);
                }
            } else {
                made = self.make_item(paragraph, name, made);
            }
        }
    }

    /// Puts `item` alone into a list of its own.
    fn isolate_item(&mut self, item: NodeId, list: NodeId) -> NodeId {
        let is_item = |cx: &Self, n: NodeId| !cx.is_vacant(n) || cx.view().is_named(n, "li");
        let next = self.dom().node(item).next_sibling();
        let more = std::iter::successors(next, |&n| self.dom().node(n).next_sibling())
            .any(|n| is_item(self, n));
        let previous = self.dom().node(item).prev_sibling();
        let before = std::iter::successors(previous, |&n| self.dom().node(n).prev_sibling())
            .any(|n| is_item(self, n));
        if before && more {
            self.edits.split_element(list, next);
        }
        if !before && !more {
            return list;
        }
        // The one item moves, not the others: a command on the whole list
        // comes here for each of them.
        let Some(own) = self.edits.clone_shallow(list) else {
            return list;
        };
        if before {
            self.edits.insert_after(list, own);
        } else {
            self.edits.insert_before(list, own);
        }
        self.edits.insert(own, item, None);
        own
    }

    /// Moves `item` into a list of the type `name`: `made` if it is right
    /// before it.
    fn change_list(
        &mut self,
        item: NodeId,
        list: NodeId,
        name: &str,
        made: Option<NodeId>,
    ) -> Option<NodeId> {
        let own = self.isolate_item(item, list);
        let own = self.edits.rename(own, name, true)?;
        Some(self.merge_lists(own, made.is_some()))
    }

    /// Joins a list with the list of the same type right before it (if
    /// `before`).
    fn merge_lists(&mut self, list: NodeId, before: bool) -> NodeId {
        if before
            && let Some(previous) = self.visible_sibling(list, false)
            && self.same_list(previous, list)
        {
            let first = self.dom().node(list).first_child();
            self.edits.move_children(list, first, previous);
            self.edits.remove(list);
            return previous;
        }
        list
    }

    fn same_list(&self, a: NodeId, b: NodeId) -> bool {
        self.named_any(a, &["ul", "ol"])
            && self.dom().element(a).map(|e| &e.name) == self.dom().element(b).map(|e| &e.name)
    }

    /// The next (or previous) sibling that shows something, or is an
    /// element.
    fn visible_sibling(&self, node: NodeId, after: bool) -> Option<NodeId> {
        let step = |n: NodeId| {
            if after {
                self.dom().node(n).next_sibling()
            } else {
                self.dom().node(n).prev_sibling()
            }
        };
        std::iter::successors(step(node), |&n| step(n))
            .find(|&n| self.view().kind(n) == Kind::Block || !self.is_vacant(n))
    }

    /// Makes a paragraph an item of a list of the type `name`: of the list
    /// next to it, or of a new one.
    fn make_item(
        &mut self,
        paragraph: &Paragraph,
        name: &str,
        made: Option<NodeId>,
    ) -> Option<NodeId> {
        if paragraph.is_rule() {
            return None;
        }
        let lines = self.lines_of(paragraph)?;
        let lines = self.drop_break(&lines, paragraph)?;
        let block = lines.parent;
        let whole = self.is_plain_block(block) && self.fills_block(&lines);
        let place = if whole { block } else { lines.first };
        let previous = self
            .visible_sibling(place, false)
            .map(|p| match made {
                Some(list) if self.dom().parent(list) == Some(p) => list,
                _ => p,
            })
            .filter(|&p| self.view().is_named(p, name));
        let after = if whole { block } else { lines.last };
        let next = self
            .visible_sibling(after, true)
            .filter(|&n| self.view().is_named(n, name));
        let item = self.edits.element("li")?;
        let list = if let Some(list) = previous {
            self.edits.insert(list, item, None);
            list
        } else if let Some(list) = next {
            let first = self.dom().node(list).first_child();
            self.edits.insert(list, item, first);
            list
        } else {
            let list = self.edits.element(name)?;
            self.edits.insert_before(lines.first, list);
            self.edits.insert(list, item, None);
            list
        };
        self.append(item, &lines);
        if whole {
            if self.dom().parent(list) == Some(block) {
                // Chromium keeps a paragraph or a heading around the list.
                if self.view().is_named(block, "div") {
                    self.edits.unwrap(block);
                }
            } else {
                self.edits.remove(block);
            }
        }
        if previous.is_some()
            && let Some(next) = next
        {
            self.merge_lists(next, true);
        }
        Some(list)
    }

    /// Takes an item out of its list: into the outer list, or its content
    /// into the place of the list.
    pub(crate) fn leave_item(&mut self, item: NodeId) {
        let Some(list) = self.dom().parent(item) else {
            return;
        };
        let own = self.isolate_item(item, list);
        let Some(outer) = self.dom().parent(own) else {
            return;
        };
        if self.named_any(outer, &["ul", "ol"]) && outer != self.root {
            self.edits.insert_before(own, item);
            self.edits.remove(own);
            return;
        }
        if self.view().is_named(outer, "li")
            && outer != self.root
            && let Some(outer_list) = self.dom().parent(outer).filter(|&l| l != self.root)
            && self.named_any(outer_list, &["ul", "ol"])
        {
            // What follows in the outer item goes with this one.
            let rest = self.dom().node(own).next_sibling();
            self.edits.insert_after(outer, item);
            self.edits.move_children(outer, rest, item);
            self.edits.remove(own);
            return;
        }
        let first = self.dom().node(item).first_child();
        let last = self.dom().node(item).last_child();
        self.edits.unwrap(item);
        self.edits.unwrap(own);
        if let (Some(first), Some(last)) = (first, last) {
            self.keep_lines(first, last);
        }
    }

    /// Puts a `<br>` before and after bare content that came out of a block,
    /// if text follows or precedes on the same line.
    fn keep_lines(&mut self, first: NodeId, last: NodeId) {
        let is_line = |cx: &Self, n: NodeId| {
            matches!(cx.view().kind(n), Kind::Text | Kind::Inline | Kind::Atom)
        };
        if is_line(self, first)
            && let Some(previous) = self.visible_sibling(first, false)
            && is_line(self, previous)
            && let Some(br) = self.edits.element("br")
        {
            self.edits.insert_after(previous, br);
        }
        // Chromium puts one before a block too.
        if is_line(self, last)
            && !self.is_vacant(last)
            && self.visible_sibling(last, true).is_some()
            && let Some(br) = self.edits.element("br")
        {
            self.edits.insert_after(last, br);
        }
    }

    /// `indent`.
    pub(crate) fn indent(&mut self) {
        let mut done: Option<NodeId> = None;
        let mut open: Option<NodeId> = None;
        for paragraph in self.selected_paragraphs() {
            if let Some((item, list)) = self.item_of(paragraph.block) {
                if done == Some(item) {
                    continue;
                }
                done = Some(item);
                open = None;
                self.indent_item(item, list);
                continue;
            }
            let node_range = if paragraph.is_rule() {
                paragraph.pieces.first().map(|p| (p.node, p.node))
            } else {
                self.lines_of(&paragraph).and_then(|lines| {
                    if self.is_plain_block(lines.parent) && self.fills_block(&lines) {
                        Some((lines.parent, lines.parent))
                    } else {
                        self.drop_break(&lines, &paragraph)
                            .map(|l| (l.first, l.last))
                    }
                })
            };
            let Some((first, last)) = node_range else {
                continue;
            };
            if let Some(quote) = open
                && self.visible_sibling(first, false) == Some(quote)
            {
                if !self.view().is_block(first)
                    && let Some(end) = self.dom().node(quote).last_child()
                    && !self.view().is_block(end)
                {
                    self.join_line(quote);
                }
                let parent = self.dom().parent(first).unwrap_or(self.root);
                self.append(
                    quote,
                    &Lines {
                        parent,
                        first,
                        last,
                    },
                );
                continue;
            }
            let Some(quote) = self.edits.element("blockquote") else {
                return;
            };
            self.edits.set_attr(quote, "style", Some(INDENT_STYLE));
            self.edits.wrap(first, last, quote);
            open = Some(quote);
        }
    }

    /// Puts a list item one level deeper: into the list next to it, or into
    /// a new one.
    fn indent_item(&mut self, item: NodeId, list: NodeId) {
        let previous = self
            .visible_sibling(item, false)
            .filter(|&n| self.same_list(n, list));
        let next = self
            .visible_sibling(item, true)
            .filter(|&n| self.same_list(n, list));
        if let Some(previous) = previous {
            self.edits.insert(previous, item, None);
            if let Some(next) = next {
                self.merge_lists(next, true);
            }
        } else if let Some(next) = next {
            let first = self.dom().node(next).first_child();
            self.edits.insert(next, item, first);
        } else if let Some(name) = self.dom().element(list).map(|e| e.local_name().to_string())
            && let Some(inner) = self.edits.element(&name)
        {
            self.edits.wrap(item, item, inner);
        }
    }

    /// `outdent`: a list item leaves its list, other paragraphs the
    /// innermost `<blockquote>` around them.
    pub(crate) fn outdent(&mut self) {
        let mut done: Option<NodeId> = None;
        // From the last paragraph to the first: each split of a quote or a
        // list then moves only the paragraph itself, not all that follows
        // it, so that the time grows with the selection.
        let mut paragraphs = self.selected_paragraphs();
        paragraphs.reverse();
        for paragraph in paragraphs {
            if let Some((item, _)) = self.item_of(paragraph.block) {
                if done != Some(item) {
                    done = Some(item);
                    self.leave_item(item);
                }
                continue;
            }
            let start = paragraph
                .pieces
                .first()
                .map(|p| p.node)
                .or(paragraph.br())
                .unwrap_or(paragraph.block);
            let quote = self
                .dom()
                .ancestors(start)
                .take_while(|&n| n != self.root)
                .find(|&n| self.view().is_named(n, "blockquote"));
            let Some(quote) = quote else {
                continue;
            };
            let range = if paragraph.is_rule() {
                Some((start, start))
            } else {
                self.lines_of(&paragraph).map(|l| (l.first, l.last))
            };
            let Some((mut first, mut last)) = range else {
                continue;
            };
            // The children of the quote that contain the paragraph.
            while let Some(parent) = self.dom().parent(first).filter(|&p| p != quote) {
                first = parent;
                last = parent;
            }
            let next = self.dom().node(last).next_sibling();
            if self.visible_sibling(last, true).is_some() {
                self.edits.split_element(quote, next);
            }
            let quote = if self.visible_sibling(first, false).is_some() {
                self.edits.split_element(quote, Some(first))
            } else {
                Some(quote)
            };
            if let Some(quote) = quote {
                self.edits.unwrap(quote);
                self.keep_lines(first, last);
            }
        }
    }

    /// The alignment of a block as the commands name it.
    pub(crate) fn alignment_of(&self, block: NodeId) -> &'static str {
        let element = std::iter::once(block)
            .chain(self.dom().ancestors(block))
            .find_map(|n| self.styles.and_then(|s| s.get(n)));
        element.map_or("left", |style| alignment_name(style))
    }

    /// `justifyLeft`, `justifyCenter`, `justifyRight`, `justifyFull`.
    pub(crate) fn justify(&mut self, align: &str) {
        let mut done: Option<NodeId> = None;
        let mut open: Option<NodeId> = None;
        for paragraph in self.selected_paragraphs() {
            let block = paragraph.block;
            if done == Some(block) || paragraph.is_rule() {
                continue;
            }
            if self.alignment_of(block) == align {
                open = None;
                continue;
            }
            if block != self.root {
                done = Some(block);
                self.set_alignment(block, align);
                continue;
            }
            let Some(lines) = self
                .lines_of(&paragraph)
                .and_then(|lines| self.drop_break(&lines, &paragraph))
            else {
                continue;
            };
            if let Some(wrapper) = open
                && self.visible_sibling(lines.first, false) == Some(wrapper)
            {
                self.join_line(wrapper);
                self.append(wrapper, &lines);
                continue;
            }
            let Some(wrapper) = self.edits.element(self.separator) else {
                return;
            };
            self.set_alignment(wrapper, align);
            self.edits.wrap(lines.first, lines.last, wrapper);
            open = Some(wrapper);
        }
    }

    fn set_alignment(&mut self, block: NodeId, align: &str) {
        let text = self
            .dom()
            .element(block)
            .and_then(|e| e.attr("style"))
            .unwrap_or_default()
            .to_owned();
        let mut style = StyleDeclarations::parse(&text, false);
        style.set_property("text-align", align, "");
        self.edits.set_attr(block, "style", Some(&style.css_text()));
    }

    /// The value of `formatBlock`: the block of all selected paragraphs.
    pub(crate) fn block_name(&self) -> String {
        let mut name: Option<String> = None;
        for paragraph in self.paragraphs() {
            let block = paragraph.block;
            let own = (block != self.root)
                .then(|| self.dom().element(block))
                .flatten()
                .map(|e| e.local_name().to_string())
                .filter(|n| format_block_name(n).is_some());
            match (own, &name) {
                (Some(own), None) => name = Some(own),
                (Some(own), Some(name)) if own == *name => {}
                _ => return String::new(),
            }
        }
        name.unwrap_or_default()
    }

    /// True if all selected paragraphs are in a list of the type `name`.
    pub(crate) fn in_list(&self, name: &str) -> bool {
        let paragraphs = self.paragraphs();
        !paragraphs.is_empty()
            && paragraphs.iter().all(|p| {
                self.item_of(p.block)
                    .is_some_and(|(_, list)| self.view().is_named(list, name))
            })
    }
}

/// The alignment of the lines of a block with the computed style `style`, as
/// the justify commands tell it.
pub(crate) fn alignment_name(style: &swb_style::ComputedStyle) -> &'static str {
    let rtl = style.direction == swb_style::Direction::Rtl;
    match style.text_align {
        TextAlign::Center | TextAlign::WebkitCenter => "center",
        TextAlign::Right | TextAlign::WebkitRight => "right",
        TextAlign::Justify => "justify",
        TextAlign::Start if rtl => "right",
        TextAlign::End if !rtl => "right",
        _ => "left",
    }
}
