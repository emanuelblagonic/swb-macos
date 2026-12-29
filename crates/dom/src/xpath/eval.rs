//! The evaluation of `XPath` expressions (`XPath` 1.0 sections 2 to 5), with the
//! conversions of [`Value`] and the document order of [`NodeSet`].

use std::collections::{HashMap, HashSet};

use html5ever::ns;

use super::{
    Axis, Comparison, Error, Expr, Function, NodeSet, Operator, Path, Start, Step, Test, Value,
    XNode,
};
use crate::tree::{Attribute, Document, ElementData, NodeData, NodeId};

/// The most work of one evaluation, in nodes visited: about a second. What
/// costs more than a visit counts as several ([`HASH_WORK`], [`SORT_WORK`]),
/// and texts count by their bytes ([`COPY_BYTES`], [`SEARCH_BYTES`]).
const MAX_WORK: usize = 50_000_000;
/// The most bytes of texts and node-sets that an evaluation holds at a time.
const MAX_HELD: usize = 64 << 20;
/// The work of putting a node into a hash set, and of sorting a node.
const HASH_WORK: usize = 3;
const SORT_WORK: usize = 8;
/// The bytes of a text whose copy, and whose search, costs as much as a visit.
const COPY_BYTES: usize = 256;
const SEARCH_BYTES: usize = 16;

pub(super) fn evaluate(doc: &Document, expr: &Expr, context: XNode) -> Result<Value, Error> {
    let context = Context {
        node: context,
        position: 1,
        size: 1,
    };
    Evaluation::new(doc).expr(expr, context)
}

/// The evaluation context (section 1).
#[derive(Clone, Copy)]
struct Context {
    node: XNode,
    position: usize,
    size: usize,
}

/// The state of an evaluation. Everything that depends on the size of the
/// document or of a text is charged before or while it runs.
///
/// `held` follows the nesting of the expression: what a call holds is released
/// when it returns, except the bytes of its value ([`Evaluation::expr`]).
struct Evaluation<'a> {
    doc: &'a Document,
    work: usize,
    held: usize,
}

fn attribute(doc: &Document, element: NodeId, index: usize) -> Option<&Attribute> {
    doc.element(element)?.attributes().get(index)
}

/// The whitespace that `number()` trims in Chromium (measured): the ASCII
/// whitespace with `\v` and `\f`, and the characters of bidirectional class
/// WS (not U+00A0, U+0085 and the format characters).
fn is_number_space(c: char) -> bool {
    matches!(c, ' ' | '\t'..='\r' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{205f}' | '\u{3000}')
}

/// Section 4.4 `number()` of a string: an optional sign, digits with a
/// point, whitespace around it, and nothing else.
fn string_to_number(text: &str) -> f64 {
    let text = text.trim_matches(is_number_space);
    let digits = text.strip_prefix('-').unwrap_or(text);
    let valid = digits.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && digits.bytes().filter(|&b| b == b'.').count() <= 1
        && digits.bytes().any(|b| b.is_ascii_digit());
    if valid {
        text.parse().unwrap_or(f64::NAN)
    } else {
        f64::NAN
    }
}

/// A number as Chromium writes it: six significant digits, without zeros at
/// the end unless there is an exponent (measured).
fn number_to_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".to_owned();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    if x == 0.0 {
        return "0".to_owned();
    }
    let scientific = format!("{x:.5e}");
    let Some((digits, exponent)) = scientific.split_once('e') else {
        return scientific;
    };
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if !(-6..6).contains(&exponent) {
        let sign = if exponent < 0 { "" } else { "+" };
        return format!("{digits}e{sign}{exponent}");
    }
    let places = usize::try_from(5 - exponent).unwrap_or(0);
    let fixed = format!("{x:.places$}");
    if fixed.contains('.') {
        fixed.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        fixed
    }
}

/// The node of the tree that holds `node`.
fn tree_node(node: XNode) -> NodeId {
    match node {
        XNode::Tree(node) | XNode::Attribute(node, _) => node,
    }
}

/// The place of `node` among the nodes of its element: the attributes come
/// after the element, in their order.
fn place_in_element(node: XNode) -> usize {
    match node {
        XNode::Tree(_) => 0,
        XNode::Attribute(_, index) => index + 1,
    }
}

impl NodeSet {
    /// Sorts the nodes in document order.
    pub fn sort(&mut self, doc: &Document) {
        self.sort_with(doc);
    }

    /// [`NodeSet::sort`]; returns the number of nodes of the document that it
    /// visited.
    fn sort_with(&mut self, doc: &Document) -> usize {
        let mut visited = 0;
        if !self.sorted
            && self.nodes.len() > 1
            && let Some(&first) = self.nodes.first()
        {
            let mut wanted: HashMap<NodeId, usize> = self
                .nodes
                .iter()
                .map(|&n| (tree_node(n), usize::MAX))
                .collect();
            let mut left = wanted.len();
            for (rank, node) in doc.descendants(doc.root(tree_node(first))).enumerate() {
                visited = rank + 1;
                if let Some(place) = wanted.get_mut(&node) {
                    *place = rank;
                    left -= 1;
                    if left == 0 {
                        break;
                    }
                }
            }
            self.nodes.sort_by_cached_key(|&node| {
                let rank = wanted.get(&tree_node(node)).copied();
                (rank, place_in_element(node))
            });
        }
        self.sorted = true;
        visited
    }
}

impl Value {
    /// The value as a string (section 4.2).
    ///
    /// # Errors
    ///
    /// The string is too long.
    pub fn to_text(&self, doc: &Document) -> Result<String, Error> {
        Evaluation::new(doc).text_of_value(self)
    }

    /// The value as a number (section 4.4).
    ///
    /// # Errors
    ///
    /// The string-value of a node is too long.
    pub fn to_number(&self, doc: &Document) -> Result<f64, Error> {
        Evaluation::new(doc).number(self)
    }

    /// The value as a boolean (section 4.3).
    pub fn to_boolean(&self) -> bool {
        match self {
            Value::Nodes(set) => !set.nodes.is_empty(),
            Value::String(text) => !text.is_empty(),
            Value::Number(x) => *x != 0.0 && !x.is_nan(),
            Value::Boolean(b) => *b,
        }
    }

    /// The bytes that the value holds.
    fn bytes(&self) -> usize {
        match self {
            Value::Nodes(set) => bytes_of_nodes(set.nodes.len()),
            Value::String(text) => text.len(),
            Value::Number(_) | Value::Boolean(_) => 0,
        }
    }
}

fn bytes_of_nodes(count: usize) -> usize {
    count.saturating_mul(size_of::<XNode>())
}

fn compare_numbers(comparison: Comparison, a: f64, b: f64) -> bool {
    match comparison {
        Comparison::Equal => a == b,
        Comparison::NotEqual => a != b,
        Comparison::Less => a < b,
        Comparison::LessOrEqual => a <= b,
        Comparison::Greater => a > b,
        Comparison::GreaterOrEqual => a >= b,
    }
}

fn flipped(comparison: Comparison) -> Comparison {
    match comparison {
        Comparison::Less => Comparison::Greater,
        Comparison::LessOrEqual => Comparison::GreaterOrEqual,
        Comparison::Greater => Comparison::Less,
        Comparison::GreaterOrEqual => Comparison::LessOrEqual,
        same => same,
    }
}

/// The part of `text` between two offsets in UTF-16 code units, as the
/// string functions count characters (measured).
fn utf16_slice(text: &str, mut inside: impl FnMut(usize) -> bool) -> String {
    let units = text
        .encode_utf16()
        .enumerate()
        .filter(|&(i, _)| inside(i))
        .map(|(_, unit)| unit);
    char::decode_utf16(units)
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// Section 4.4 `round()`: halves go up, and a small negative number to -0.
fn round(x: f64) -> f64 {
    if x == 0.0 {
        // Keeps the sign of zero.
        x
    } else if (-0.5..0.0).contains(&x) {
        -0.0
    } else if x.is_finite() {
        (x + 0.5).floor()
    } else {
        x
    }
}

/// `XPath` `mod`: the sign of the dividend, as `%` in Rust.
fn arithmetic(operator: Operator, a: f64, b: f64) -> f64 {
    match operator {
        Operator::Add => a + b,
        Operator::Subtract => a - b,
        Operator::Multiply => a * b,
        Operator::Divide => a / b,
        Operator::Modulo => a % b,
    }
}

impl<'a> Evaluation<'a> {
    fn new(doc: &'a Document) -> Evaluation<'a> {
        Evaluation {
            doc,
            work: 0,
            held: 0,
        }
    }

    fn charge(&mut self, work: usize) -> Result<(), Error> {
        self.work = self.work.saturating_add(work);
        if self.work > MAX_WORK {
            return Err(Error::TooComplex);
        }
        Ok(())
    }

    /// Counts bytes that the evaluation is about to hold.
    fn hold(&mut self, bytes: usize) -> Result<(), Error> {
        self.held = self.held.saturating_add(bytes);
        if self.held > MAX_HELD {
            return Err(Error::TooComplex);
        }
        Ok(())
    }

    /// Goes back to `held` bytes, and then holds `nodes` nodes.
    fn hold_only(&mut self, held: usize, nodes: usize) -> Result<(), Error> {
        self.held = held;
        self.hold(bytes_of_nodes(nodes))
    }

    /// Charges for a new copy of `text` and makes it.
    fn copy(&mut self, text: &str) -> Result<String, Error> {
        self.charge(1 + text.len() / COPY_BYTES)?;
        self.hold(text.len())?;
        Ok(text.to_owned())
    }

    /// The string-value of a node (section 5).
    fn text_of(&mut self, node: XNode) -> Result<String, Error> {
        let doc = self.doc;
        let node = match node {
            XNode::Attribute(element, index) => {
                let attribute = attribute(doc, element, index);
                return self.copy(attribute.map_or("", |a| &a.value));
            }
            XNode::Tree(node) => node,
        };
        match doc.get(node).map(|n| &n.data) {
            Some(NodeData::Comment(text) | NodeData::Text(text)) => self.copy(text),
            Some(NodeData::ProcessingInstruction { data, .. }) => self.copy(data),
            _ => {
                let mut out = String::new();
                for below in doc.descendants(node) {
                    self.charge(1)?;
                    if let Some(NodeData::Text(text)) = doc.get(below).map(|n| &n.data) {
                        self.charge(text.len() / COPY_BYTES)?;
                        self.hold(text.len())?;
                        out.push_str(text);
                    }
                }
                Ok(out)
            }
        }
    }

    /// The root of the tree of `node`.
    fn root(&mut self, node: NodeId) -> Result<NodeId, Error> {
        let mut root = node;
        for ancestor in self.doc.ancestors(node) {
            self.charge(1)?;
            root = ancestor;
        }
        Ok(root)
    }

    /// The first node of a set in document order.
    fn first(&mut self, set: &NodeSet) -> Result<Option<XNode>, Error> {
        let doc = self.doc;
        let Some(&any) = set.nodes.first() else {
            return Ok(None);
        };
        if set.sorted || set.nodes.len() == 1 {
            return Ok(Some(any));
        }
        self.charge(set.nodes.len().saturating_mul(HASH_WORK))?;
        let held = self.held;
        self.hold(bytes_of_nodes(set.nodes.len()))?;
        let wanted: HashSet<NodeId> = set.nodes.iter().map(|&n| tree_node(n)).collect();
        let root = self.root(tree_node(any))?;
        let mut found = None;
        for node in doc.descendants(root) {
            self.charge(1)?;
            if wanted.contains(&node) {
                found = Some(node);
                break;
            }
        }
        self.held = held;
        let here = set.nodes.iter().filter(|&&n| Some(tree_node(n)) == found);
        Ok(here.min_by_key(|&&n| place_in_element(n)).copied())
    }

    /// The string of a value (section 4.2).
    fn text_of_value(&mut self, value: &Value) -> Result<String, Error> {
        match value {
            Value::Nodes(set) => match self.first(set)? {
                Some(node) => self.text_of(node),
                None => Ok(String::new()),
            },
            Value::String(text) => self.copy(text),
            Value::Number(x) => Ok(number_to_string(*x)),
            Value::Boolean(b) => Ok(b.to_string()),
        }
    }

    /// [`Evaluation::text_of_value`] of a value that nothing else needs.
    fn text(&mut self, value: Value) -> Result<String, Error> {
        match value {
            Value::String(text) => {
                self.charge(1 + text.len() / COPY_BYTES)?;
                Ok(text)
            }
            value => self.text_of_value(&value),
        }
    }

    /// The number of a value (section 4.4).
    fn number(&mut self, value: &Value) -> Result<f64, Error> {
        match value {
            Value::Number(x) => Ok(*x),
            Value::Boolean(b) => Ok(f64::from(u8::from(*b))),
            Value::String(text) => self.parse_number(text),
            Value::Nodes(_) => {
                let text = self.text_of_value(value)?;
                self.parse_number(&text)
            }
        }
    }

    fn parse_number(&mut self, text: &str) -> Result<f64, Error> {
        self.charge(text.len() / SEARCH_BYTES)?;
        Ok(string_to_number(text))
    }

    fn expr(&mut self, expr: &Expr, cx: Context) -> Result<Value, Error> {
        self.charge(1)?;
        let held = self.held;
        let value = self.value(expr, cx)?;
        self.held = held;
        self.hold(value.bytes())?;
        Ok(value)
    }

    fn value(&mut self, expr: &Expr, cx: Context) -> Result<Value, Error> {
        Ok(match expr {
            Expr::Or(list) | Expr::And(list) => {
                let until = matches!(expr, Expr::Or(_));
                let held = self.held;
                for part in list {
                    if self.expr(part, cx)?.to_boolean() == until {
                        return Ok(Value::Boolean(until));
                    }
                    self.held = held;
                }
                Value::Boolean(!until)
            }
            Expr::Union(list) => self.union(list, cx)?,
            Expr::Compare(comparison, sides) => {
                let a = self.expr(&sides.0, cx)?;
                let b = self.expr(&sides.1, cx)?;
                Value::Boolean(self.compare(*comparison, &a, &b)?)
            }
            Expr::Arithmetic(operator, sides) => {
                let a = self.expr(&sides.0, cx)?;
                let b = self.expr(&sides.1, cx)?;
                let (a, b) = (self.number(&a)?, self.number(&b)?);
                Value::Number(arithmetic(*operator, a, b))
            }
            Expr::Negate(inner) => {
                let value = self.expr(inner, cx)?;
                Value::Number(-self.number(&value)?)
            }
            Expr::String(text) => Value::String(self.copy(text)?),
            Expr::Number(x) => Value::Number(*x),
            Expr::Call(function, arguments) => self.call(*function, arguments, cx)?,
            Expr::Path(path) => Value::Nodes(self.path(path, cx)?),
        })
    }

    fn union(&mut self, list: &[Expr], cx: Context) -> Result<Value, Error> {
        let mut nodes = Vec::new();
        let mut seen = HashSet::new();
        let held = self.held;
        for part in list {
            let set = self.nodes(part, cx)?;
            self.charge(set.nodes.len().saturating_mul(HASH_WORK))?;
            nodes.extend(set.nodes.into_iter().filter(|&n| seen.insert(n)));
            self.hold_only(held, nodes.len())?;
        }
        Ok(Value::Nodes(NodeSet {
            nodes,
            sorted: false,
        }))
    }

    /// The value of `expr`, which must be a node-set.
    fn nodes(&mut self, expr: &Expr, cx: Context) -> Result<NodeSet, Error> {
        match self.expr(expr, cx)? {
            Value::Nodes(set) => Ok(set),
            _ => Err(Error::Conversion),
        }
    }

    /// True if two values that are not node-sets compare (section 3.4).
    fn compare_plain(
        &mut self,
        comparison: Comparison,
        a: &Value,
        b: &Value,
    ) -> Result<bool, Error> {
        let equality = match comparison {
            Comparison::Equal => true,
            Comparison::NotEqual => false,
            _ => return self.compare_as_numbers(comparison, a, b),
        };
        let same = match (a, b) {
            (Value::Boolean(_), _) | (_, Value::Boolean(_)) => a.to_boolean() == b.to_boolean(),
            // NaN is not equal to anything.
            (Value::String(a), Value::String(b)) => {
                self.charge(a.len().min(b.len()) / COPY_BYTES)?;
                a == b
            }
            _ => return self.compare_as_numbers(comparison, a, b),
        };
        Ok(same == equality)
    }

    fn compare_as_numbers(
        &mut self,
        comparison: Comparison,
        a: &Value,
        b: &Value,
    ) -> Result<bool, Error> {
        let (a, b) = (self.number(a)?, self.number(b)?);
        Ok(compare_numbers(comparison, a, b))
    }

    /// Section 3.4: a node-set compares if one of its nodes does.
    fn compare(&mut self, comparison: Comparison, a: &Value, b: &Value) -> Result<bool, Error> {
        match (a, b) {
            (Value::Nodes(_), Value::Boolean(_)) | (Value::Boolean(_), Value::Nodes(_)) => {
                let (a, b) = (
                    Value::Boolean(a.to_boolean()),
                    Value::Boolean(b.to_boolean()),
                );
                self.compare_plain(comparison, &a, &b)
            }
            (Value::Nodes(a), Value::Nodes(b)) => self.compare_sets(comparison, a, b),
            (Value::Nodes(set), other) => self.any_node(comparison, set, other),
            (other, Value::Nodes(set)) => self.any_node(flipped(comparison), set, other),
            _ => self.compare_plain(comparison, a, b),
        }
    }

    fn any_node(
        &mut self,
        comparison: Comparison,
        set: &NodeSet,
        other: &Value,
    ) -> Result<bool, Error> {
        let held = self.held;
        for &node in &set.nodes {
            let value = Value::String(self.text_of(node)?);
            if self.compare_plain(comparison, &value, other)? {
                return Ok(true);
            }
            self.held = held;
        }
        Ok(false)
    }

    /// Two node-sets compare if two of their nodes do. The work is linear in
    /// the texts: no comparison needs each pair.
    fn compare_sets(
        &mut self,
        comparison: Comparison,
        a: &NodeSet,
        b: &NodeSet,
    ) -> Result<bool, Error> {
        if !matches!(comparison, Comparison::Equal | Comparison::NotEqual) {
            return self.compare_set_numbers(comparison, a, b);
        }
        let mut right = HashSet::new();
        for &node in &b.nodes {
            let held = self.held;
            if !right.insert(self.text_of(node)?) {
                self.held = held;
            }
            if comparison == Comparison::NotEqual && right.len() > 1 {
                // Any text differs from one of two different ones.
                return Ok(!a.nodes.is_empty());
            }
        }
        if right.is_empty() {
            return Ok(false);
        }
        let held = self.held;
        for &node in &a.nodes {
            let text = self.text_of(node)?;
            if right.contains(&text) == (comparison == Comparison::Equal) {
                return Ok(true);
            }
            self.held = held;
        }
        Ok(false)
    }

    /// [`Evaluation::compare_sets`] by size: one of the right numbers
    /// compares with a left one if the largest (`<`, `<=`) or the smallest
    /// (`>`, `>=`) does.
    fn compare_set_numbers(
        &mut self,
        comparison: Comparison,
        a: &NodeSet,
        b: &NodeSet,
    ) -> Result<bool, Error> {
        let largest = matches!(comparison, Comparison::Less | Comparison::LessOrEqual);
        let held = self.held;
        let mut limit = f64::NAN;
        for &node in &b.nodes {
            let text = self.text_of(node)?;
            let x = self.parse_number(&text)?;
            // `max` and `min` give the other number for NaN.
            limit = if largest { limit.max(x) } else { limit.min(x) };
            self.held = held;
        }
        for &node in &a.nodes {
            let text = self.text_of(node)?;
            let x = self.parse_number(&text)?;
            if compare_numbers(comparison, x, limit) {
                return Ok(true);
            }
            self.held = held;
        }
        Ok(false)
    }

    // ----- Paths -----

    fn path(&mut self, path: &Path, cx: Context) -> Result<NodeSet, Error> {
        let held = self.held;
        let mut set = match &path.start {
            Start::Context => NodeSet {
                nodes: vec![cx.node],
                sorted: true,
            },
            // The root of an attribute is the attribute (measured).
            Start::Root => NodeSet {
                nodes: vec![match cx.node {
                    XNode::Attribute(..) => cx.node,
                    XNode::Tree(node) => XNode::Tree(self.root(node)?),
                }],
                sorted: true,
            },
            Start::Filter(expr, predicates) => {
                let mut set = self.nodes(expr, cx)?;
                if !predicates.is_empty() {
                    self.sort(&mut set)?;
                }
                for predicate in predicates {
                    set.nodes = self.filter(set.nodes, predicate)?;
                }
                set
            }
        };
        for step in &path.steps {
            set = self.step(&set, step)?;
            // The nodes that the step came from are gone.
            self.hold_only(held, set.nodes.len())?;
        }
        Ok(set)
    }

    fn sort(&mut self, set: &mut NodeSet) -> Result<(), Error> {
        if !set.sorted && set.nodes.len() > 1 {
            self.charge(set.nodes.len().saturating_mul(SORT_WORK))?;
        }
        let visited = set.sort_with(self.doc);
        self.charge(visited)
    }

    fn step(&mut self, from: &NodeSet, step: &Step) -> Result<NodeSet, Error> {
        // Only these axes give each node for one context node at most.
        let distinct = matches!(step.axis, Axis::Child | Axis::Attribute | Axis::Itself);
        let single = from.nodes.len() < 2;
        let mut seen = HashSet::new();
        let mut nodes = Vec::new();
        let held = self.held;
        for &context in &from.nodes {
            let mut found = self.axis(context, step)?;
            for predicate in &step.predicates {
                found = self.filter(found, predicate)?;
            }
            if distinct || single {
                nodes.append(&mut found);
            } else {
                self.charge(found.len().saturating_mul(HASH_WORK))?;
                nodes.extend(found.into_iter().filter(|&n| seen.insert(n)));
            }
            self.hold_only(held, nodes.len())?;
        }
        let forward = !matches!(
            step.axis,
            Axis::Ancestor | Axis::AncestorOrSelf | Axis::Preceding | Axis::PrecedingSibling
        );
        let sorted = (single && forward) || (from.sorted && matches!(step.axis, Axis::Itself));
        Ok(NodeSet { nodes, sorted })
    }

    /// The nodes that pass a predicate (section 2.4).
    fn filter(&mut self, nodes: Vec<XNode>, predicate: &Expr) -> Result<Vec<XNode>, Error> {
        let size = nodes.len();
        if let Expr::Number(x) = predicate {
            let mut nodes = nodes.into_iter().enumerate();
            let kept = nodes.find(|(i, _)| (i + 1) as f64 == *x);
            return Ok(kept.map(|(_, node)| node).into_iter().collect());
        }
        let mut out = Vec::new();
        let held = self.held;
        for (i, node) in nodes.into_iter().enumerate() {
            let cx = Context {
                node,
                position: i + 1,
                size,
            };
            let kept = match self.expr(predicate, cx)? {
                Value::Number(x) => cx.position as f64 == x,
                value => value.to_boolean(),
            };
            self.held = held;
            if kept {
                out.push(node);
            }
        }
        Ok(out)
    }

    /// The nodes of an axis (section 2.2) that pass the node test, in the
    /// order of the axis.
    fn axis(&mut self, context: XNode, step: &Step) -> Result<Vec<XNode>, Error> {
        let doc = self.doc;
        let axis = step.axis;
        let node = match (context, axis) {
            (XNode::Attribute(..), Axis::Itself | Axis::DescendantOrSelf) => {
                return self.passing(std::iter::once(context), step);
            }
            (XNode::Attribute(element, _), Axis::Parent) => {
                return self.passing(std::iter::once(XNode::Tree(element)), step);
            }
            (XNode::Attribute(element, _), Axis::Ancestor | Axis::AncestorOrSelf) => {
                let own = (axis == Axis::AncestorOrSelf).then_some(context);
                let up = std::iter::once(element).chain(doc.ancestors(element));
                return self.passing(own.into_iter().chain(up.map(XNode::Tree)), step);
            }
            (XNode::Attribute(element, _), Axis::Following) => {
                self.root(element)?;
                let below = doc.descendants(element).skip(1);
                let all = below.chain(following(doc, element));
                return self.passing(all.map(XNode::Tree), step);
            }
            (XNode::Attribute(element, _), Axis::Preceding) => element,
            (XNode::Attribute(..), _) => return Ok(Vec::new()),
            (XNode::Tree(node), _) => node,
        };
        match axis {
            Axis::Ancestor => self.passing(doc.ancestors(node).map(XNode::Tree), step),
            Axis::AncestorOrSelf => {
                let all = std::iter::once(node).chain(doc.ancestors(node));
                self.passing(all.map(XNode::Tree), step)
            }
            Axis::Attribute => {
                let count = doc.element(node).map_or(0, |e| e.attributes().len());
                self.passing((0..count).map(|i| XNode::Attribute(node, i)), step)
            }
            Axis::Child => self.passing(doc.children(node).map(XNode::Tree), step),
            Axis::Descendant => self.passing(doc.descendants(node).skip(1).map(XNode::Tree), step),
            Axis::DescendantOrSelf => self.passing(doc.descendants(node).map(XNode::Tree), step),
            Axis::Following => {
                // The iterator climbs all ancestors.
                self.root(node)?;
                self.passing(following(doc, node).map(XNode::Tree), step)
            }
            Axis::FollowingSibling => {
                let all = std::iter::successors(next_sibling(doc, node), |&n| next_sibling(doc, n));
                self.passing(all.map(XNode::Tree), step)
            }
            Axis::Namespace => Ok(Vec::new()),
            Axis::Parent => self.passing(doc.parent(node).into_iter().map(XNode::Tree), step),
            Axis::Preceding => {
                // Document order up to the node, without its ancestors.
                let root = self.root(node)?;
                let mut ancestors = HashSet::new();
                for ancestor in doc.ancestors(node) {
                    self.charge(HASH_WORK)?;
                    ancestors.insert(ancestor);
                }
                let mut before = Vec::new();
                for other in doc.descendants(root) {
                    self.charge(1)?;
                    if other == node {
                        break;
                    }
                    if !ancestors.contains(&other) {
                        self.hold(size_of::<XNode>())?;
                        before.push(XNode::Tree(other));
                    }
                }
                self.passing(before.into_iter().rev(), step)
            }
            Axis::PrecedingSibling => {
                let all = std::iter::successors(prev_sibling(doc, node), |&n| prev_sibling(doc, n));
                self.passing(all.map(XNode::Tree), step)
            }
            Axis::Itself => self.passing(std::iter::once(context), step),
        }
    }

    fn passing(
        &mut self,
        nodes: impl Iterator<Item = XNode>,
        step: &Step,
    ) -> Result<Vec<XNode>, Error> {
        // A long name costs more than a visit.
        let cost = 1 + match &step.test {
            Test::Name(ns, name) => {
                (ns.as_ref().map_or(0, String::len) + name.len()) / SEARCH_BYTES
            }
            Test::InNamespace(ns) => ns.len() / SEARCH_BYTES,
            _ => 0,
        };
        let mut out = Vec::new();
        for node in nodes {
            self.charge(cost)?;
            if self.passes(node, step) {
                self.hold(size_of::<XNode>())?;
                out.push(node);
            }
        }
        Ok(out)
    }

    /// The node test (section 2.3). A name test or `*` matches the principal
    /// node type of the axis: attributes on the `attribute` axis, elements on
    /// the others.
    fn passes(&self, node: XNode, step: &Step) -> bool {
        let doc = self.doc;
        let node = match node {
            XNode::Attribute(element, index) => {
                let Some(a) = attribute(doc, element, index) else {
                    return false;
                };
                // Declarations of namespaces are no attributes.
                if a.name.ns == ns!(xmlns) {
                    return false;
                }
                let named = step.axis == Axis::Attribute;
                return match &step.test {
                    Test::Any => true,
                    Test::AnyName => named,
                    Test::InNamespace(ns) => named && *a.name.ns == **ns,
                    Test::Name(None, name) => {
                        // On an HTML element of an HTML document the name of the
                        // test is lowercased, and the attribute name is not
                        // (measured: `@Bar` does not find the attribute `Bar`).
                        let html = doc.element(element).is_some_and(ElementData::is_html)
                            && !doc.is_in_xml_document(element);
                        named
                            && a.name.ns == ns!()
                            && if html {
                                *a.name.local == *name.to_ascii_lowercase()
                            } else {
                                *a.name.local == **name
                            }
                    }
                    Test::Name(Some(ns), name) => {
                        named && *a.name.ns == **ns && *a.name.local == **name
                    }
                    _ => false,
                };
            }
            XNode::Tree(node) => node,
        };
        let Some(data) = doc.get(node).map(|n| &n.data) else {
            return false;
        };
        let element = match data {
            NodeData::Element(e) => Some(e),
            _ => None,
        };
        match &step.test {
            Test::Any => true,
            Test::Text => matches!(data, NodeData::Text(_)),
            Test::Comment => matches!(data, NodeData::Comment(_)),
            Test::ProcessingInstruction(wanted) => match data {
                NodeData::ProcessingInstruction { target, .. } => {
                    wanted.as_ref().is_none_or(|w| w == target)
                }
                _ => false,
            },
            Test::AnyName => element.is_some(),
            Test::InNamespace(ns) => element.is_some_and(|e| *e.name.ns == **ns),
            Test::Name(prefixed, name) => element.is_some_and(|e| {
                // In an HTML document the names of HTML elements are compared
                // without case, and a name without a prefix means the HTML
                // namespace; elsewhere a name without a prefix means no
                // namespace, and names are exact (measured).
                let html_document = !doc.is_in_xml_document(node);
                let wanted = match prefixed {
                    Some(ns) => &**ns,
                    None if html_document => "http://www.w3.org/1999/xhtml",
                    None => "",
                };
                *e.name.ns == *wanted
                    && if html_document && e.is_html() {
                        (*e.name.local).eq_ignore_ascii_case(name)
                    } else {
                        *e.name.local == **name
                    }
            }),
        }
    }

    // ----- Functions (section 4) -----

    fn call(&mut self, function: Function, list: &[Expr], cx: Context) -> Result<Value, Error> {
        // The functions of one optional node-set or string argument take the
        // context node without it.
        let context = || {
            Value::Nodes(NodeSet {
                nodes: vec![cx.node],
                sorted: true,
            })
        };
        let mut values = Vec::with_capacity(list.len());
        for argument in list {
            values.push(self.expr(argument, cx)?);
        }
        let mut values = values.into_iter();
        let first = values.next();
        let boolean = |b| Ok(Value::Boolean(b));
        match function {
            Function::Last => return Ok(Value::Number(cx.size as f64)),
            Function::Position => return Ok(Value::Number(cx.position as f64)),
            Function::True => return boolean(true),
            Function::False => return boolean(false),
            Function::Boolean => return boolean(first.is_some_and(|v| v.to_boolean())),
            Function::Not => return boolean(!first.is_some_and(|v| v.to_boolean())),
            Function::Count | Function::Sum => {
                let Some(Value::Nodes(set)) = first else {
                    return Err(Error::Conversion);
                };
                if function == Function::Count {
                    return Ok(Value::Number(set.nodes.len() as f64));
                }
                let mut sum = 0.0;
                let held = self.held;
                for node in set.nodes {
                    let text = self.text_of(node)?;
                    sum += self.parse_number(&text)?;
                    self.held = held;
                }
                return Ok(Value::Number(sum));
            }
            Function::LocalName | Function::NamespaceUri | Function::Name => {
                let Value::Nodes(set) = first.unwrap_or_else(context) else {
                    return Err(Error::Conversion);
                };
                let first = self.first(&set)?;
                let name = first.map(|node| node_name(self.doc, node, function));
                let name = name.unwrap_or_default();
                self.charge(name.len() / COPY_BYTES)?;
                return Ok(Value::String(name));
            }
            Function::Id => return self.id(first, cx),
            Function::Number | Function::Floor | Function::Ceiling | Function::Round => {
                let x = self.number(&first.unwrap_or_else(context))?;
                return Ok(Value::Number(match function {
                    Function::Floor => x.floor(),
                    Function::Ceiling => x.ceil(),
                    Function::Round => round(x),
                    _ => x,
                }));
            }
            Function::Substring => {
                let text = self.text(first.unwrap_or_else(context))?;
                self.charge(text.len() / 2)?;
                self.hold(text.len())?;
                let mut numbers = Vec::new();
                for value in values {
                    numbers.push(round(self.number(&value)?));
                }
                let start = numbers.first().copied().unwrap_or(f64::NAN);
                let length = numbers.get(1).copied().unwrap_or(f64::INFINITY);
                return Ok(Value::String(utf16_slice(&text, |i| {
                    let position = (i + 1) as f64;
                    position >= start && position < start + length
                })));
            }
            _ => {}
        }
        self.text_call(function, first.unwrap_or_else(context), values, cx)
    }

    /// The functions whose arguments are all strings.
    fn text_call(
        &mut self,
        function: Function,
        first: Value,
        others: impl Iterator<Item = Value>,
        cx: Context,
    ) -> Result<Value, Error> {
        let mut texts = Vec::new();
        for value in std::iter::once(first).chain(others) {
            texts.push(self.text(value)?);
        }
        let bytes: usize = texts.iter().map(String::len).sum();
        self.charge(match function {
            Function::String | Function::Concat => bytes / COPY_BYTES,
            Function::NormalizeSpace => bytes / 4,
            Function::Translate => bytes,
            _ => bytes / SEARCH_BYTES,
        })?;
        // The result can be as long as the arguments.
        self.hold(bytes)?;
        let text = |i: usize| texts.get(i).map_or("", String::as_str);
        let (a, b) = (text(0), text(1));
        Ok(match function {
            Function::Concat => Value::String(texts.concat()),
            Function::StartsWith => Value::Boolean(a.starts_with(b)),
            Function::Contains => Value::Boolean(a.contains(b)),
            Function::SubstringBefore => {
                Value::String(a.split_once(b).map_or("", |(x, _)| x).to_owned())
            }
            Function::SubstringAfter => {
                Value::String(a.split_once(b).map_or("", |(_, x)| x).to_owned())
            }
            Function::StringLength => Value::Number(a.encode_utf16().count() as f64),
            Function::NormalizeSpace => {
                let mut out = String::new();
                for word in a.split([' ', '\t', '\r', '\n']).filter(|w| !w.is_empty()) {
                    if !out.is_empty() {
                        out.push(' ');
                    }
                    out.push_str(word);
                }
                Value::String(out)
            }
            Function::Translate => {
                let mut map: HashMap<char, Option<char>> = HashMap::new();
                let mut to = text(2).chars();
                for from in b.chars() {
                    let into = to.next();
                    map.entry(from).or_insert(into);
                }
                let translated = a
                    .chars()
                    .filter_map(|c| map.get(&c).copied().unwrap_or(Some(c)));
                Value::String(translated.collect())
            }
            Function::Lang => Value::Boolean(self.lang(a, cx)?),
            _ => Value::String(a.to_owned()),
        })
    }

    /// `id()`: the elements with the ids, in the order of the ids.
    fn id(&mut self, argument: Option<Value>, cx: Context) -> Result<Value, Error> {
        let mut ids = String::new();
        match argument {
            Some(Value::Nodes(set)) => {
                let held = self.held;
                for node in set.nodes {
                    ids.push(' ');
                    ids += &self.text_of(node)?;
                    self.held = held;
                    self.hold(ids.len())?;
                }
            }
            Some(value) => ids = self.text(value)?,
            None => {}
        }
        // The ids of the document of the context node; of the shadow tree
        // for a node in one (measured: a detached node sees the ids of its
        // document).
        let node = tree_node(cx.node);
        let root = self.root(node)?;
        let root = if self.doc.node(root).data.as_shadow_root().is_some() {
            root
        } else {
            self.doc.node_document(node)
        };
        self.charge(ids.len() / 4)?;
        let mut asked = HashSet::new();
        let mut seen = HashSet::new();
        let mut nodes = Vec::new();
        for id in ids
            .split([' ', '\t', '\r', '\n'])
            .filter(|id| !id.is_empty())
        {
            if !asked.insert(id) {
                continue;
            }
            self.charge(HASH_WORK + self.doc.id_lookup_work(root, id))?;
            if let Some(element) = self.doc.get_element_by_id(root, id)
                && seen.insert(element)
            {
                nodes.push(XNode::Tree(element));
            }
        }
        Ok(Value::Nodes(NodeSet {
            nodes,
            sorted: false,
        }))
    }

    /// `lang()`: the nearest `xml:lang` attribute (not `lang`, measured).
    fn lang(&mut self, wanted: &str, cx: Context) -> Result<bool, Error> {
        let doc = self.doc;
        // An attribute has no parent to look at (measured).
        let XNode::Tree(node) = cx.node else {
            return Ok(false);
        };
        let mut language = None;
        for node in std::iter::once(node).chain(doc.ancestors(node)) {
            let attributes = doc.element(node).map_or(&[][..], |e| e.attributes());
            self.charge(1 + attributes.len())?;
            language = attributes
                .iter()
                .find(|a| a.name.ns == ns!(xml) && &*a.name.local == "lang");
            if language.is_some() {
                break;
            }
        }
        let Some(language) = language else {
            return Ok(false);
        };
        let Some((start, rest)) = language.value.split_at_checked(wanted.len()) else {
            return Ok(false);
        };
        Ok(start.eq_ignore_ascii_case(wanted) && (rest.is_empty() || rest.starts_with('-')))
    }
}

fn next_sibling(doc: &Document, node: NodeId) -> Option<NodeId> {
    doc.get(node)?.next_sibling
}

fn prev_sibling(doc: &Document, node: NodeId) -> Option<NodeId> {
    doc.get(node)?.prev_sibling
}

/// The nodes after `node` in document order that are not below it.
fn following(doc: &Document, node: NodeId) -> impl Iterator<Item = NodeId> {
    std::iter::once(node)
        .chain(doc.ancestors(node))
        .flat_map(|n| std::iter::successors(next_sibling(doc, n), |&s| next_sibling(doc, s)))
        .flat_map(|n| doc.descendants(n))
}

/// `name()`, `local-name()` and `namespace-uri()` of a node.
fn node_name(doc: &Document, node: XNode, function: Function) -> String {
    let name = match node {
        XNode::Attribute(element, index) => attribute(doc, element, index).map(|a| &a.name),
        XNode::Tree(node) => match doc.get(node).map(|n| &n.data) {
            Some(NodeData::Element(e)) => Some(&e.name),
            Some(NodeData::ProcessingInstruction { target, .. }) => {
                return match function {
                    Function::NamespaceUri => String::new(),
                    _ => target.clone(),
                };
            }
            _ => None,
        },
    };
    let Some(name) = name else {
        return String::new();
    };
    match (function, &name.prefix) {
        (Function::NamespaceUri, _) => name.ns.to_string(),
        (Function::Name, Some(prefix)) => format!("{prefix}:{}", name.local),
        _ => name.local.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::XPath;
    use super::*;
    use crate::parse_html;

    fn value(doc: &Document, text: &str) -> Result<Value, Error> {
        let xpath = XPath::parse(text, &mut |_| None)?;
        xpath.evaluate(doc, XNode::Tree(NodeId::DOCUMENT))
    }

    /// Hostile expressions end with an error and without a deep recursion.
    #[test]
    fn limits() {
        let doc = parse_html(&"<i>".repeat(400));
        for text in [
            "(".repeat(100_000),
            "-".repeat(100_000) + "1",
            "1".to_owned() + &"+1".repeat(100_000),
            "a[".repeat(100_000),
            "not(".repeat(100_000),
        ] {
            assert_eq!(value(&doc, &text), Err(Error::TooComplex));
        }
        let slow = "//*[count(//*[count(//*[count(//*) > 1]) > 1]) > 1]";
        assert_eq!(value(&doc, slow), Err(Error::TooComplex));
        // Long lists are no nesting.
        let long = "1=2".to_owned() + &" or 1=2".repeat(10_000);
        assert_eq!(value(&doc, &long), Ok(Value::Boolean(false)));
    }

    /// Chains of operators are levels of the tree as nesting is: the two do
    /// not multiply. Without the limit these expressions overflow the stack
    /// in the evaluation or in the drop of the tree.
    #[test]
    fn chains_and_nesting_share_one_limit() {
        let doc = parse_html("<p>1</p>");
        let chains = |inner: &str| {
            let chain = |operator: &str| format!("{operator}1").repeat(128);
            let (times, plus, less, equal) = (chain("*"), chain("+"), chain("<"), chain("="));
            format!("{inner}{times}{plus}{less}{equal}")
        };
        let nested = |open: &str, close: &str| {
            (0..100).fold("1".to_owned(), |e, _| {
                format!("{open}{}{close}", chains(&e))
            })
        };
        for (open, close) in [
            ("(", ")"),
            ("//p[", "]"),
            ("(//p)[", "]"),
            ("number(", ")"),
            ("concat('', ", ")"),
            ("-(", ")"),
            ("(1 or ", ")"),
            ("count(//p | //p[", "])"),
        ] {
            let text = nested(open, close);
            let parsed = XPath::parse(&text, &mut |_| None);
            assert_eq!(parsed, Err(Error::TooComplex), "{open}{close}");
            // The parts of a text that ends with an error go too.
            let cut = text.get(..text.len() - 1).unwrap();
            assert!(XPath::parse(cut, &mut |_| None).is_err());
        }
        // One chain, and nesting to the limit of the parser.
        let long = "1".to_owned() + &"+1".repeat(250);
        assert_eq!(value(&doc, &long), Ok(Value::Number(251.0)));
        assert_eq!(
            value(&doc, &("1".to_owned() + &"+1".repeat(256))),
            Err(Error::TooComplex)
        );
        for (open, close, levels) in [
            ("(1+", ")", 120),
            ("//p[", "]", 120),
            ("(//p)[", "]", 120),
            // The sign and the parenthesis are two.
            ("-(1 or ", ")", 60),
        ] {
            let text = format!("{}1{}", open.repeat(levels), close.repeat(levels));
            let xpath = XPath::parse(&text, &mut |_| None).unwrap();
            assert!(
                xpath
                    .clone()
                    .evaluate(&doc, XNode::Tree(NodeId::DOCUMENT))
                    .is_ok()
            );
        }
    }

    /// The nodes of a tree, and the copies of the namespaces, are limited.
    #[test]
    fn many_nodes() {
        let steps = "a/".repeat(150_000) + "a";
        assert_eq!(XPath::parse(&steps, &mut |_| None), Err(Error::TooComplex));
        let names = "p:a/".repeat(1000) + "a";
        let long = "n".repeat(10_000);
        let parsed = XPath::parse(&names, &mut |_| Some(long.clone()));
        assert_eq!(parsed, Err(Error::TooComplex));
        assert!(XPath::parse(&names, &mut |_| Some("urn:a".to_owned())).is_ok());
    }

    /// The nodes that a string-value or the first node of an unsorted set
    /// visits are work: each of these visits 100 million nodes and more.
    #[test]
    fn hidden_walks_are_work() {
        let doc = parse_html(&format!("<div>{}</div>", "<b></b>".repeat(10_000)));
        for text in [
            "count(//b[string(..) = 'x'])",
            "count(//b[.. = 'x'])",
            "count(//b[number(..) = 1])",
            "sum(//b/ancestor::*[//b = 'x'])+count(//b[contains(.., 'x')])",
            "count(//b[string((//b) | (//i)) = 'z'])",
            "count(//b[name((//b) | (//i)) = 'z'])",
            "count(//b[(//b | //i)[1]])",
        ] {
            assert_eq!(value(&doc, text), Err(Error::TooComplex), "{text}");
        }
        let few = parse_html(&format!("<div>{}</div>", "<b></b>".repeat(500)));
        assert_eq!(
            value(&few, "count(//b[string(..) = ''])"),
            Ok(Value::Number(500.0))
        );
        // The climb to the root of a deep tree.
        let mut deep = Document::new();
        let mut at = NodeId::DOCUMENT;
        for _ in 0..20_000 {
            let name = html5ever::QualName::new(None, ns!(html), "i".into());
            let i = NodeData::Element(ElementData::new(name, Vec::new()));
            let i = deep.create_node(i).unwrap();
            deep.append_child(at, i).unwrap();
            at = i;
        }
        for text in [
            "count(//i[/a])",
            "count(//i/following::i)",
            "count(//i[lang('x')])",
        ] {
            assert_eq!(value(&deep, text), Err(Error::TooComplex), "{text}");
        }
    }

    /// An evaluation holds a limited number of bytes at a time, however many
    /// arguments, comparisons or nested predicates keep them.
    #[test]
    fn held_bytes_are_limited() {
        let doc = parse_html(&format!("<p>{}</p>", "y".repeat(1 << 20)));
        let concat = |count: usize| {
            let arguments = vec!["string(/)"; count].join(",");
            format!("string-length(concat({arguments}))")
        };
        let mib = f64::from(1 << 20);
        assert_eq!(value(&doc, &concat(20)), Ok(Value::Number(20.0 * mib)));
        assert_eq!(value(&doc, &concat(100)), Err(Error::TooComplex));
        // What a predicate held is free for the next node.
        let nodes = parse_html(&format!(
            "<p>{}</p>{}",
            "y".repeat(1 << 20),
            "<i></i>".repeat(200)
        ));
        assert_eq!(
            value(&nodes, "count(//i[string(/) = 'x'])"),
            Ok(Value::Number(0.0))
        );
        let many = parse_html(&"<i></i>".repeat(50_000));
        let sets = vec!["//node()"; 200].join(",");
        assert_eq!(
            value(&many, &format!("concat({sets})")),
            Err(Error::TooComplex)
        );
    }

    /// Node-sets compare without a look at each pair.
    #[test]
    fn sets_compare() {
        let doc = parse_html("<a>1</a><a>1</a><b>1</b><b>x</b><i>1</i><u>2</u><s></s>");
        for (text, expected) in [
            ("//a = //i", true),
            ("//a != //i", false),
            ("//a != //b", true),
            ("//b != //a", true),
            ("//a = //u", false),
            ("//a != //q", false),
            ("//q != //b", false),
            ("//a < //u", true),
            ("//a < //i", false),
            ("//a <= //i", true),
            ("//u > //b", true),
            ("//b > //u", false),
            ("//a >= //s", false),
            ("//a < //q", false),
        ] {
            assert_eq!(value(&doc, text), Ok(Value::Boolean(expected)), "{text}");
        }
        let same = parse_html(&("<a>1</a>".repeat(20_000) + &"<b>1</b>".repeat(20_000)));
        assert_eq!(value(&same, "//a != //b"), Ok(Value::Boolean(false)));
    }

    #[test]
    fn strings_of_numbers() {
        for (x, text) in [
            (1.0 / 3.0, "0.333333"),
            (123_456_789.0, "1.23457e+8"),
            (999_999.0, "999999"),
            (999_999.7, "1.00000e+6"),
            (1.234_567_89e-6, "0.00000123457"),
            (1e-7, "1.00000e-7"),
            (-1.5, "-1.5"),
            (100.0, "100"),
        ] {
            assert_eq!(number_to_string(x), text);
        }
    }
}
