//! The style commands: bold, colors, fonts, links, and the removal of all
//! formatting, for the text of the selection.
//!
//! <https://w3c.github.io/editing/docs/execCommand/#inline-formatting-command-definitions>
//! with Chromium's elements and order (measured): an element that gives a
//! conflicting value is split around the selection and loses it, its other
//! content gets it back, and each run of selected siblings gets one new
//! element.

use std::collections::{HashMap, HashSet};

use swb_dom::NodeId;
use swb_style::cssom::StyleDeclarations;
use swb_style::{ComputedStyle, FontFamily, FontStyle, TextDecorationLine, VerticalAlign};

use super::cx::{Cx, Spot};
use super::flow::{Kind, child_at};

/// A property that a style command sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Prop {
    Bold,
    Italic,
    Underline,
    Strike,
    /// Subscript and superscript.
    Script,
    Color,
    Background,
    Family,
    Size,
    Link,
}

/// A property and its new value.
///
/// The values: `bold`/`normal`, `italic`/`normal`, `underline`/`none`,
/// `line-through`/`none`, `sub`/`super`/`baseline`, a CSS color, a font
/// family, a font size from 1 to 7, a URL (empty: no link).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StyleChange {
    pub(crate) prop: Prop,
    pub(crate) value: String,
}

impl Prop {
    /// The CSS property.
    fn css(self) -> &'static str {
        match self {
            Prop::Bold => "font-weight",
            Prop::Italic => "font-style",
            Prop::Underline | Prop::Strike => "text-decoration-line",
            Prop::Script => "vertical-align",
            Prop::Color => "color",
            Prop::Background => "background-color",
            Prop::Family => "font-family",
            Prop::Size => "font-size",
            Prop::Link => "",
        }
    }

    /// The attribute of `<font>`.
    fn font_attr(self) -> Option<&'static str> {
        match self {
            Prop::Color => Some("color"),
            Prop::Family => Some("face"),
            Prop::Size => Some("size"),
            _ => None,
        }
    }

    /// The value without the style, for the properties that commands
    /// toggle.
    pub(crate) fn off(self) -> &'static str {
        match self {
            Prop::Bold | Prop::Italic => "normal",
            Prop::Script => "baseline",
            Prop::Link => "",
            _ => "none",
        }
    }

    /// True if the value of an element is what its parent has too.
    fn inherits(self) -> bool {
        matches!(
            self,
            Prop::Bold | Prop::Italic | Prop::Color | Prop::Family | Prop::Size
        )
    }
}

/// The element without attributes that stands for a value.
fn tag_of(prop: Prop, value: &str) -> Option<&'static str> {
    Some(match (prop, value) {
        (Prop::Bold, "bold") => "b",
        (Prop::Italic, "italic") => "i",
        (Prop::Underline, "underline") => "u",
        (Prop::Strike, "line-through") => "strike",
        (Prop::Script, "sub") => "sub",
        (Prop::Script, "super") => "sup",
        _ => return None,
    })
}

/// The value that an element gives by its name.
fn value_of_tag(name: &str) -> Option<(Prop, &'static str)> {
    Some(match name {
        "b" | "strong" => (Prop::Bold, "bold"),
        "i" | "em" => (Prop::Italic, "italic"),
        "u" => (Prop::Underline, "underline"),
        "s" | "strike" => (Prop::Strike, "line-through"),
        "sub" => (Prop::Script, "sub"),
        "sup" => (Prop::Script, "super"),
        _ => return None,
    })
}

/// Elements that `removeFormat` removes.
fn is_formatting(name: &str) -> bool {
    matches!(
        name,
        "acronym"
            | "b"
            | "bdo"
            | "big"
            | "cite"
            | "code"
            | "del"
            | "dfn"
            | "em"
            | "font"
            | "i"
            | "ins"
            | "kbd"
            | "mark"
            | "nobr"
            | "q"
            | "s"
            | "samp"
            | "small"
            | "span"
            | "strike"
            | "strong"
            | "sub"
            | "sup"
            | "tt"
            | "u"
            | "var"
    )
}

/// The CSS size of a legacy font size.
fn css_size(value: &str) -> &'static str {
    match value {
        "1" => "x-small",
        "2" => "small",
        "3" => "medium",
        "4" => "large",
        "5" => "x-large",
        "6" => "xx-large",
        _ => "xxx-large",
    }
}

/// A CSS color in one form, to compare it.
fn plain_color(text: &str) -> String {
    match swb_style::parse_canvas_color(text) {
        Some(swb_style::Color::Rgba(c)) => swb_style::canvas_color_text(c),
        _ => text.trim().to_ascii_lowercase(),
    }
}

/// `font-family` as CSS text.
fn family_text(families: &[FontFamily]) -> String {
    let names: Vec<String> = families
        .iter()
        .map(|f| match f {
            FontFamily::Generic(generic) => generic.css_name().to_owned(),
            FontFamily::Named(name) => {
                let plain = name.starts_with(|c: char| c.is_ascii_alphabetic())
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
                if plain {
                    name.to_string()
                } else {
                    format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
                }
            }
        })
        .collect();
    names.join(", ")
}

/// The value of `prop` in a computed style.
pub(super) fn computed_value(prop: Prop, style: &ComputedStyle) -> String {
    let decoration = |line, name: &str| {
        if style.text_decoration_line.contains(line) {
            name.to_owned()
        } else {
            "none".to_owned()
        }
    };
    match prop {
        Prop::Bold if style.font_weight >= 600.0 => "bold".to_owned(),
        Prop::Bold => "normal".to_owned(),
        Prop::Italic if style.font_style == FontStyle::Normal => "normal".to_owned(),
        Prop::Italic => "italic".to_owned(),
        Prop::Underline => decoration(TextDecorationLine::UNDERLINE, "underline"),
        Prop::Strike => decoration(TextDecorationLine::LINE_THROUGH, "line-through"),
        Prop::Script => match style.vertical_align {
            VerticalAlign::Keyword(k) => match k {
                swb_style::VerticalAlignKeyword::Sub => "sub".to_owned(),
                swb_style::VerticalAlignKeyword::Super => "super".to_owned(),
                _ => "baseline".to_owned(),
            },
            VerticalAlign::LengthPercentage(_) => "baseline".to_owned(),
        },
        Prop::Color => swb_style::canvas_color_text(style.color),
        Prop::Background => {
            swb_style::canvas_color_text(style.background_color.resolve(style.color))
        }
        Prop::Family => family_text(&style.font_family),
        Prop::Size => format!("{}px", style.font_size),
        Prop::Link => String::new(),
    }
}

/// The text of the selection, as the style commands see it.
struct Chosen {
    /// The texts, line breaks and objects, in tree order.
    leaves: Vec<NodeId>,
    /// The leaves and every element that contains one.
    touched: HashSet<NodeId>,
    /// The leaves and the inline elements with nothing else in them.
    full: HashSet<NodeId>,
}

/// The new element that keeps a style on content outside of the selection.
#[derive(Clone, Debug)]
enum Wrapper {
    /// One for a style.
    Style(StyleChange),
    /// A copy of an element.
    Copy(NodeId),
}

impl Cx<'_> {
    /// The value of `prop` that `element` itself gives: by its `style`
    /// attribute, its name or an attribute.
    fn own_value(&self, element: NodeId, prop: Prop) -> Option<String> {
        let e = self.dom().element(element).filter(|e| e.is_html())?;
        let name: &str = e.local_name();
        if prop == Prop::Link {
            return (name == "a").then(|| e.attr("href").unwrap_or_default().to_owned());
        }
        if let Some(text) = e.attr("style") {
            let block = StyleDeclarations::parse(text, false);
            let value = block.property_value(prop.css());
            if !value.is_empty() {
                let has = |word: &str| value.split_whitespace().any(|w| w == word);
                return Some(match prop {
                    Prop::Bold => {
                        let bold = value == "bold"
                            || value == "bolder"
                            || value.parse::<f32>().is_ok_and(|w| w >= 600.0);
                        if bold { "bold" } else { "normal" }.to_owned()
                    }
                    Prop::Underline if has("underline") => "underline".to_owned(),
                    Prop::Strike if has("line-through") => "line-through".to_owned(),
                    Prop::Underline | Prop::Strike => return None,
                    Prop::Color | Prop::Background => plain_color(&value),
                    _ => value,
                });
            }
        }
        if name == "font" {
            let value = e.attr(prop.font_attr()?)?;
            return Some(if prop == Prop::Color {
                plain_color(value)
            } else {
                value.to_owned()
            });
        }
        value_of_tag(name)
            .filter(|(p, _)| *p == prop)
            .map(|(_, value)| value.to_owned())
    }

    /// The value of `prop` for the text in `leaf`. `changed`: elements whose
    /// computed style is out of date.
    fn effective(&self, leaf: NodeId, prop: Prop, changed: &HashSet<NodeId>) -> String {
        let view = self.view();
        let mut element = self.dom().parent_element(leaf);
        while let Some(e) = element {
            let inline = view.is_inline(e);
            let parent = self.dom().parent_element(e);
            if inline && let Some(value) = self.own_value(e, prop) {
                return value;
            }
            let style = self
                .styles
                .and_then(|s| s.get(e))
                .filter(|_| !changed.contains(&e));
            if let Some(style) = style {
                let value = computed_value(prop, style);
                if prop.inherits() {
                    let above = parent
                        .filter(|_| inline)
                        .and_then(|p| self.styles.and_then(|s| s.get(p)))
                        .map(|s| computed_value(prop, s));
                    if above.as_ref() != Some(&value) {
                        return value;
                    }
                } else {
                    let set = match prop {
                        Prop::Background => !value.ends_with(", 0)"),
                        _ => value != prop.off(),
                    };
                    if set {
                        return value;
                    }
                }
            }
            if e == self.root {
                break;
            }
            element = parent;
        }
        prop.off().to_owned()
    }

    /// Runs one style command on the selection.
    pub(crate) fn apply_style(&mut self, change: &StyleChange) {
        let Some(chosen) = self.choose() else {
            return;
        };
        let prop = change.prop;
        let mut wanted = match prop {
            Prop::Color | Prop::Background => plain_color(&change.value),
            _ => change.value.clone(),
        };
        if prop == Prop::Background && wanted.ends_with(", 0)") {
            // Transparent is no style.
            prop.off().clone_into(&mut wanted);
        }
        let mut changed = HashSet::new();
        for owner in self.owners(&chosen, |cx, e| {
            cx.own_value(e, prop)
                .is_some_and(|value| value != wanted || prop == Prop::Link)
        }) {
            let kept = match prop {
                Prop::Link => Wrapper::Copy(owner),
                _ => Wrapper::Style(StyleChange {
                    prop,
                    value: self.own_value(owner, prop).unwrap_or_default(),
                }),
            };
            for part in self.isolate(owner, &chosen, &kept) {
                changed.insert(part);
                self.strip(part, prop);
            }
        }
        if prop == Prop::Link && wanted.is_empty() {
            self.select_leaves(&chosen);
            return;
        }
        let mut done: HashSet<NodeId> = HashSet::new();
        for &leaf in &chosen.leaves {
            if done.contains(&leaf) {
                continue;
            }
            let (first, last) = self.run_at(leaf, &chosen);
            let mut wrong = false;
            let mut inside = Vec::new();
            for node in self.siblings(first, last) {
                for n in self.dom().descendants(node) {
                    if chosen.full.contains(&n) {
                        inside.push(n);
                    }
                }
            }
            for n in &inside {
                if self.dom().element(*n).is_none() || self.view().kind(*n) != Kind::Inline {
                    done.insert(*n);
                    wrong = wrong || self.effective(*n, prop, &changed) != wanted;
                }
            }
            done.insert(leaf);
            if !wrong {
                continue;
            }
            // The style is on the new element, not on those in it.
            let mut ends = (first, last);
            for n in inside {
                if self.view().is_inline(n) && self.own_value(n, prop).is_some() {
                    let children = (
                        self.dom().node(n).first_child(),
                        self.dom().node(n).last_child(),
                    );
                    let gone = self.strip(n, prop);
                    changed.insert(n);
                    if gone {
                        if n == ends.0
                            && let Some(c) = children.0
                        {
                            ends.0 = c;
                        }
                        if n == ends.1
                            && let Some(c) = children.1
                        {
                            ends.1 = c;
                        }
                    }
                }
            }
            self.wrap_run(ends.0, ends.1, change);
        }
        self.select_leaves(&chosen);
    }

    /// `removeFormat`: the text of the selection loses its formatting
    /// elements (not its links).
    pub(crate) fn remove_format(&mut self) {
        let Some(chosen) = self.choose() else {
            return;
        };
        let owners = self.owners(&chosen, |cx, e| {
            cx.dom()
                .element(e)
                .is_some_and(|e| e.is_html() && is_formatting(e.local_name()))
        });
        for owner in owners {
            for part in self.isolate(owner, &chosen, &Wrapper::Copy(owner)) {
                self.edits.unwrap(part);
            }
        }
        if let (Some(&first), Some(&last)) = (chosen.leaves.first(), chosen.leaves.last()) {
            // The ends go into the texts.
            if self.dom().char_data(first).is_some() && !matches!(self.selection.0, Spot::Text(..))
            {
                self.selection.0 = Spot::Text(first, 0);
            }
            if let Some(text) = self.dom().char_data(last)
                && !matches!(self.selection.1, Spot::Text(..))
            {
                self.selection.1 = Spot::Text(last, text.len());
            }
        }
        self.select_leaves(&chosen);
    }

    /// The selected texts and objects; the texts at the ends are split.
    /// `None` if there are none.
    fn choose(&mut self) -> Option<Chosen> {
        let leaves = self.selected_leaves();
        let first = *leaves.first()?;
        let last = *leaves.last()?;
        let mut leaves = leaves;
        if let Spot::Text(node, offset) = self.selection.1
            && node == last
            && offset < self.dom().char_data(node).map_or(0, str::len)
        {
            self.edits.split_text(node, offset);
        }
        if let Spot::Text(node, offset) = self.selection.0
            && node == first
            && offset > 0
            && let Some(rest) = self.edits.split_text(node, offset)
        {
            if self.selection.1 == self.selection.0 || node == last {
                let end = match self.selection.1 {
                    Spot::Text(n, end) if n == node => end - offset,
                    _ => 0,
                };
                self.selection.1 = Spot::Text(rest, end);
            }
            self.selection.0 = Spot::Text(rest, 0);
            leaves[0] = rest;
        }
        let mut touched: HashSet<NodeId> = HashSet::new();
        let mut elements: Vec<(usize, NodeId)> = Vec::new();
        let mut depths: HashMap<NodeId, usize> = HashMap::new();
        for &leaf in &leaves {
            touched.insert(leaf);
            let mut chain = Vec::new();
            let mut base = 0;
            for a in self.dom().ancestors(leaf) {
                if let Some(&depth) = depths.get(&a) {
                    base = depth + 1;
                    break;
                }
                chain.push(a);
                if a == self.root {
                    break;
                }
            }
            for a in chain.into_iter().rev() {
                touched.insert(a);
                depths.insert(a, base);
                elements.push((base, a));
                base += 1;
            }
        }
        elements.sort_by_key(|e| std::cmp::Reverse(e.0));
        let mut full: HashSet<NodeId> = leaves.iter().copied().collect();
        let view = self.view();
        for (_, element) in elements {
            let all = view.is_inline(element)
                && self
                    .dom()
                    .children(element)
                    .all(|c| full.contains(&c) || self.is_nothing(c));
            if all {
                full.insert(element);
            }
        }
        Some(Chosen {
            leaves,
            touched,
            full,
        })
    }

    /// True for a node that does not count for a style: a comment, an empty
    /// text.
    fn is_nothing(&self, node: NodeId) -> bool {
        match self.view().kind(node) {
            Kind::Skip => true,
            Kind::Text => self.dom().char_data(node).is_some_and(str::is_empty),
            _ => false,
        }
    }

    /// The texts, line breaks and objects in the selection, in tree order.
    pub(crate) fn selected_leaves(&self) -> Vec<NodeId> {
        let (start, end) = self.range();
        let dom = self.dom();
        let view = self.view();
        let mut leaves = Vec::new();
        // The first node after the selection, with the nodes around it: a
        // walk in tree order ends there. (A comparison of places would walk
        // over the siblings of each node.)
        let stop = if dom.char_data(end.node).is_some() {
            None
        } else {
            child_at(dom, end).or_else(|| self.after(end.node))
        };
        let around_stop: HashSet<NodeId> = dom.ancestors(stop.unwrap_or(end.node)).collect();
        let mut current = match dom.char_data(start.node) {
            Some(text) if start.offset as usize >= text.len() && start != end => {
                self.after(start.node)
            }
            Some(_) => Some(start.node),
            None => child_at(dom, start).or_else(|| self.after(start.node)),
        };
        while let Some(node) = current {
            if Some(node) == stop {
                break;
            }
            let kind = view.kind(node);
            let next = match kind {
                Kind::Inline | Kind::Block => {
                    dom.node(node).first_child().or_else(|| self.after(node))
                }
                _ => self.after(node),
            };
            current = next;
            match kind {
                Kind::Text => {
                    let text = dom.char_data(node).unwrap_or_default();
                    let none_of_it = node == end.node && end.offset == 0 && start.node != node;
                    if !text.is_empty() && !none_of_it && !self.is_between_blocks(node, text) {
                        leaves.push(node);
                    }
                }
                Kind::Br | Kind::Atom => leaves.push(node),
                _ => {}
            }
            let enters = matches!(kind, Kind::Inline | Kind::Block);
            if !enters && (node == end.node || around_stop.contains(&node)) {
                break;
            }
        }
        leaves
    }

    /// True for white space between blocks, which shows nothing.
    fn is_between_blocks(&self, node: NodeId, text: &str) -> bool {
        let view = self.view();
        let edge = |n: Option<NodeId>| {
            n.is_none_or(|n| matches!(view.kind(n), Kind::Block | Kind::Rule | Kind::Island))
        };
        text.chars().all(swb_dom::is_html_whitespace)
            && view.white_space(node).0
            && edge(self.dom().node(node).prev_sibling())
            && edge(self.dom().node(node).next_sibling())
    }

    /// The inline elements around the selected text that `test` accepts, an
    /// outer one before those in it.
    fn owners(&self, chosen: &Chosen, test: impl Fn(&Self, NodeId) -> bool) -> Vec<NodeId> {
        let view = self.view();
        let mut seen = HashSet::new();
        let mut owners = Vec::new();
        for &leaf in &chosen.leaves {
            let mut chain = Vec::new();
            for a in self.dom().ancestors(leaf) {
                if a == self.root || !seen.insert(a) {
                    break;
                }
                if view.is_inline(a) && test(self, a) {
                    chain.push(a);
                }
            }
            owners.extend(chain.into_iter().rev());
        }
        owners
    }

    /// Splits `owner` so that its children without selected text are in
    /// parts of their own, and gives the text outside of the selection that
    /// stays in the other parts `kept`. Returns the other parts.
    fn isolate(&mut self, owner: NodeId, chosen: &Chosen, kept: &Wrapper) -> Vec<NodeId> {
        let mut parts = Vec::new();
        let mut part = owner;
        let mut current = self.dom().node(owner).first_child();
        let mut last: Option<bool> = None;
        while let Some(child) = current {
            current = self.dom().node(child).next_sibling();
            if self.is_nothing(child) {
                continue;
            }
            let touched = chosen.touched.contains(&child);
            if last.is_some_and(|l| l != touched) {
                match self.edits.split_element(part, Some(child)) {
                    Some(next) => part = next,
                    None => return parts,
                }
            }
            if touched && parts.last() != Some(&part) {
                parts.push(part);
            }
            last = Some(touched);
        }
        // The text outside of the selection deeper in.
        let mut stack: Vec<NodeId> = parts.clone();
        while let Some(element) = stack.pop() {
            let mut run: Option<(NodeId, NodeId)> = None;
            let mut runs = Vec::new();
            for child in self.dom().children(element).collect::<Vec<_>>() {
                if self.is_nothing(child) {
                    continue;
                }
                if chosen.touched.contains(&child) {
                    runs.extend(run.take());
                    if self.view().kind(child) == Kind::Inline {
                        stack.push(child);
                    }
                } else {
                    run = Some((run.map_or(child, |r| r.0), child));
                }
            }
            runs.extend(run);
            for (first, last) in runs {
                match kept {
                    Wrapper::Style(change) => self.wrap_run(first, last, change),
                    Wrapper::Copy(of) => {
                        if let Some(copy) = self.edits.clone_shallow(*of) {
                            self.edits.wrap(first, last, copy);
                        }
                    }
                }
            }
        }
        parts
    }

    /// Takes the value of `prop` from `element`. Returns true if this
    /// removed the element.
    fn strip(&mut self, element: NodeId, prop: Prop) -> bool {
        let Some(e) = self.dom().element(element) else {
            return false;
        };
        let name = e.local_name().to_string();
        let mut plain = name == "span" || name == "font";
        if let Some(text) = e.attr("style").map(str::to_owned)
            && prop != Prop::Link
        {
            let mut block = StyleDeclarations::parse(&text, false);
            let old = block.property_value(prop.css());
            if !old.is_empty() {
                let rest: Vec<&str> = match prop {
                    Prop::Underline => old
                        .split_whitespace()
                        .filter(|w| *w != "underline")
                        .collect(),
                    Prop::Strike => old
                        .split_whitespace()
                        .filter(|w| *w != "line-through")
                        .collect(),
                    _ => Vec::new(),
                };
                if rest.is_empty() {
                    block.remove_property(prop.css());
                    // The rest of the expanded shorthand.
                    for name in [
                        "text-decoration-style",
                        "text-decoration-color",
                        "text-decoration-thickness",
                    ] {
                        if block.property_value(name) == "initial" {
                            block.remove_property(name);
                        }
                    }
                } else {
                    block.set_property(prop.css(), &rest.join(" "), "");
                }
                let text = block.css_text();
                self.edits.set_attr(
                    element,
                    "style",
                    Some(&text).filter(|t| !t.is_empty()).map(String::as_str),
                );
            }
        }
        if name == "font"
            && let Some(attr) = prop.font_attr()
        {
            self.edits.set_attr(element, attr, None);
        }
        let tag = prop == Prop::Link || value_of_tag(&name).is_some_and(|(p, _)| p == prop);
        plain = plain || tag;
        let bare = self
            .dom()
            .element(element)
            .is_none_or(|e| e.attributes().is_empty());
        if plain && (bare || prop == Prop::Link) {
            self.edits.unwrap(element);
            return true;
        }
        if tag {
            self.edits.rename(element, "span", true);
            return true;
        }
        false
    }

    /// The run of selected siblings that starts at `leaf`: the largest
    /// nodes with only selected content.
    fn run_at(&self, leaf: NodeId, chosen: &Chosen) -> (NodeId, NodeId) {
        let dom = self.dom();
        let holds = |leaf: Option<&NodeId>, element: NodeId| {
            leaf.is_some_and(|&l| dom.ancestors(l).any(|a| a == element))
        };
        let holds_all = |element: NodeId| {
            holds(chosen.leaves.first(), element) && holds(chosen.leaves.last(), element)
        };
        let mut first = leaf;
        while let Some(parent) = dom.parent(first)
            && chosen.full.contains(&parent)
            && !holds_all(parent)
        {
            first = parent;
        }
        let mut last = first;
        let mut next = dom.node(first).next_sibling();
        while let Some(node) = next {
            if chosen.full.contains(&node) {
                last = node;
            } else if !self.is_nothing(node) {
                break;
            }
            next = dom.node(node).next_sibling();
        }
        (first, last)
    }

    /// The siblings `first..=last`.
    fn siblings(&self, first: NodeId, last: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut next = Some(first);
        while let Some(node) = next {
            out.push(node);
            if node == last {
                break;
            }
            next = self.dom().node(node).next_sibling();
        }
        out
    }

    /// Gives the siblings `first..=last` a style: on the element that has
    /// only them in it if it can take it, else with a new element.
    fn wrap_run(&mut self, first: NodeId, last: NodeId, change: &StyleChange) {
        let prop = change.prop;
        let value = change.value.as_str();
        if prop == Prop::Link {
            if let Some(link) = self.edits.element("a") {
                self.edits.set_attr(link, "href", Some(value));
                self.edits.wrap(first, last, link);
            }
            return;
        }
        let tag = tag_of(prop, value).filter(|_| !self.css);
        if let Some(tag) = tag {
            if let Some(wrapper) = self.edits.element(tag) {
                self.edits.wrap(first, last, wrapper);
                self.merge_with_neighbors(wrapper);
            }
            return;
        }
        let font = prop.font_attr().filter(|_| !self.css);
        let name = if font.is_some() { "font" } else { "span" };
        let holder = self.sole_holder(first, last, name);
        let wrapper = if let Some(holder) = holder {
            holder
        } else {
            let Some(new) = self.edits.element(name) else {
                return;
            };
            self.edits.wrap(first, last, new);
            new
        };
        if let Some(attr) = font {
            let value = if prop == Prop::Color {
                font_color(value)
            } else {
                value.to_owned()
            };
            self.edits.set_attr(wrapper, attr, Some(&value));
        } else {
            self.set_css(wrapper, prop, value);
        }
        if holder.is_none() {
            self.merge_with_neighbors(wrapper);
        }
    }

    /// Sets a property in the `style` attribute of `element`.
    fn set_css(&mut self, element: NodeId, prop: Prop, value: &str) {
        let text = self
            .dom()
            .element(element)
            .and_then(|e| e.attr("style"))
            .unwrap_or_default()
            .to_owned();
        let mut block = StyleDeclarations::parse(&text, false);
        let value = match prop {
            Prop::Size => css_size(value).to_owned(),
            Prop::Underline | Prop::Strike => {
                let old = block.property_value(prop.css());
                let mut words: Vec<&str> =
                    old.split_whitespace().filter(|w| *w != "none").collect();
                if value != "none" && !words.contains(&value) {
                    words.push(value);
                }
                if words.is_empty() {
                    "none".to_owned()
                } else {
                    words.join(" ")
                }
            }
            _ => value.to_owned(),
        };
        block.set_property(prop.css(), &value, "");
        let text = block.css_text();
        self.edits.set_attr(element, "style", Some(&text));
    }

    /// The element `name` around `first..=last` with nothing else in it.
    fn sole_holder(&self, first: NodeId, last: NodeId, name: &str) -> Option<NodeId> {
        let dom = self.dom();
        let view = self.view();
        let (mut first, mut last) = (first, last);
        loop {
            if dom.node(first).prev_sibling().is_some() || dom.node(last).next_sibling().is_some() {
                return None;
            }
            let parent = dom.parent(first).filter(|&p| view.is_inline(p))?;
            // With `styleWithCSS` the element that has only the run in it
            // takes the style, whatever it is (measured).
            if view.is_named(parent, name) || (self.css && dom.element(parent).is_some()) {
                return Some(parent);
            }
            (first, last) = (parent, parent);
        }
    }

    /// Joins a new element with an equal one next to it.
    fn merge_with_neighbors(&mut self, element: NodeId) {
        let same =
            |cx: &Self, other: NodeId| match (cx.dom().element(element), cx.dom().element(other)) {
                (Some(a), Some(b)) => a.name == b.name && a.attributes() == b.attributes(),
                _ => false,
            };
        if let Some(next) = self.dom().node(element).next_sibling()
            && same(self, next)
        {
            let first = self.dom().node(next).first_child();
            self.edits.move_children(next, first, element);
            self.edits.remove(next);
        }
        if let Some(previous) = self.dom().node(element).prev_sibling()
            && same(self, previous)
        {
            let first = self.dom().node(element).first_child();
            self.edits.move_children(element, first, previous);
            self.edits.remove(element);
        }
    }

    /// Puts the selection around the selected leaves.
    fn select_leaves(&mut self, chosen: &Chosen) {
        let mut ends = self.selection;
        for (spot, after) in [(&mut ends.0, false), (&mut ends.1, true)] {
            let node = match *spot {
                Spot::Text(..) => continue,
                Spot::Before(node) | Spot::After(node) | Spot::In(node) => node,
            };
            // The spot of a node that moved is still right.
            if self.dom().is_connected(node) || chosen.leaves.is_empty() {
                continue;
            }
            let leaf = if after {
                chosen.leaves.last()
            } else {
                chosen.leaves.first()
            };
            if let Some(&leaf) = leaf {
                *spot = match (self.dom().char_data(leaf), after) {
                    (Some(text), true) => Spot::Text(leaf, text.len()),
                    (Some(_), false) => Spot::Text(leaf, 0),
                    (None, true) => Spot::After(leaf),
                    (None, false) => Spot::Before(leaf),
                };
            }
        }
        self.selection = ends;
    }

    /// Before the inline `node` moves into `block`: its text keeps the font
    /// and the color that the page gave it (Chromium). The font of a heading
    /// or a `<pre>` is not one that the page gave. Returns the node to move:
    /// `node`, or an element around it.
    pub(crate) fn keep_look(&mut self, node: NodeId, block: NodeId) -> NodeId {
        let view = self.view();
        if view.is_named(block, "pre") {
            // Text that joins a `<pre>` becomes a part of it (Chromium, measured).
            return node;
        }
        let source = view.block_of(node);
        let own = !["h1", "h2", "h3", "h4", "h5", "h6", "pre"]
            .iter()
            .any(|name| view.is_named(source, name));
        let base = if own {
            Some(source)
        } else {
            self.dom().parent_element(source)
        };
        let (Some(from), Some(to), Some(old)) = (
            base.and_then(|b| view.style(b)),
            view.style(block),
            view.style(source),
        ) else {
            return node;
        };
        // The text of the page for the color, if an element here gives it. The
        // color of the host is not one that the page gave to this text.
        let color = std::iter::once(source)
            .chain(self.dom().ancestors(source))
            .take_while(|&n| n != self.root)
            .filter_map(|n| self.dom().element(n)?.attr("style"))
            .map(|text| StyleDeclarations::parse(text, false).property_value("color"))
            .find(|color| !color.is_empty());
        let of_host = view.style(self.root).map(|s| s.color);
        let is_text = self.dom().char_data(node).is_some();
        if is_text && self.is_vacant(node) {
            return node;
        }
        let element = view.style(node).filter(|_| !is_text);
        let mut style = StyleDeclarations::default();
        let mut add = |name: &str, get: &dyn Fn(&ComputedStyle) -> String| {
            let changed = element.is_some_and(|e| get(e) != get(old));
            if get(from) != get(to) && !changed {
                style.set_property(name, &get(from), "");
            }
        };
        add("font-size", &|s| format!("{}px", s.font_size));
        add("font-weight", &|s| weight_text(s.font_weight));
        add("font-style", &|s| computed_value(Prop::Italic, s));
        add("font-family", &|s| family_text(&s.font_family));
        if color.is_some() || of_host != Some(from.color) {
            add("color", &|s| computed_value(Prop::Color, s));
        }
        if let Some(color) = color.filter(|_| !style.property_value("color").is_empty()) {
            style.set_property("color", &color, "");
        }
        if style.is_empty() {
            return node;
        }
        if is_text {
            let Some(span) = self.edits.element("span") else {
                return node;
            };
            self.edits.set_attr(span, "style", Some(&style.css_text()));
            self.edits.wrap(node, node, span);
            return span;
        }
        if !self.view().is_inline(node) {
            return node;
        }
        let text = self
            .dom()
            .element(node)
            .and_then(|e| e.attr("style"))
            .unwrap_or_default()
            .to_owned();
        let mut block = StyleDeclarations::parse(&text, false);
        for i in 0..style.len() {
            if let Some(name) = style.item(i) {
                block.set_property(&name, &style.property_value(&name), "");
            }
        }
        self.edits.set_attr(node, "style", Some(&block.css_text()));
        node
    }

    /// The style of the text at the caret or at the start of the selection,
    /// with what the next typed text gets.
    pub(crate) fn current_value(&self, prop: Prop) -> String {
        if let Some(change) = self.typing.changes.iter().rev().find(|c| c.prop == prop) {
            return change.value.clone();
        }
        for (name, attrs) in self.typing.wrappers.iter().rev() {
            let by_tag = value_of_tag(name).filter(|(p, _)| *p == prop);
            if let Some((_, value)) = by_tag {
                return value.to_owned();
            }
            let attr = prop.font_attr().filter(|_| name == "font");
            if let Some(attr) = attr
                && let Some(a) = attrs.iter().find(|a| &*a.name.local == attr)
            {
                return a.value.clone();
            }
        }
        match self.style_leaf() {
            Some(leaf) => self.effective(leaf, prop, &HashSet::new()),
            // No text: the style of the host.
            None => self
                .styles
                .and_then(|s| s.get(self.root))
                .map_or_else(|| prop.off().to_owned(), |s| computed_value(prop, s)),
        }
    }

    /// How the selection has the value `on` of `prop`: all of its text, or
    /// some of it (and not all). A caret has the value of the text before it
    /// and what the next text gets.
    pub(crate) fn has_value(&self, prop: Prop, on: &str) -> (bool, bool) {
        let leaves = self.selected_leaves();
        if self.is_collapsed() || leaves.is_empty() {
            return (self.current_value(prop) == on, false);
        }
        let none = HashSet::new();
        let (mut yes, mut no) = (false, false);
        for leaf in leaves {
            if self.effective(leaf, prop, &none) == on {
                yes = true;
            } else {
                no = true;
            }
            if yes && no {
                break;
            }
        }
        (yes && !no, yes && no)
    }

    /// The node whose style the queries tell: the first selected text, or
    /// the text before the caret.
    pub(crate) fn style_leaf(&self) -> Option<NodeId> {
        if !self.is_collapsed()
            && let Some(&leaf) = self.selected_leaves().first()
        {
            return Some(leaf);
        }
        let place = self.caret()?;
        let node = place.boundary(self.dom()).node;
        if self.dom().char_data(node).is_some() {
            return Some(node);
        }
        place.paragraph.br().or_else(|| {
            place
                .paragraph
                .pieces
                .iter()
                .rev()
                .find(|p| p.at < place.at)
                .or(place.paragraph.pieces.first())
                .map(|p| p.node)
        })
    }
}

fn weight_text(weight: f32) -> String {
    match weight {
        400.0 => "normal".to_owned(),
        700.0 => "bold".to_owned(),
        weight => weight.to_string(),
    }
}

/// The `color` attribute for a CSS color: `#rrggbb` if it is opaque.
fn font_color(value: &str) -> String {
    match swb_style::parse_canvas_color(value) {
        Some(swb_style::Color::Rgba(c)) => swb_style::canvas_color_text(c),
        _ => value.to_owned(),
    }
}
