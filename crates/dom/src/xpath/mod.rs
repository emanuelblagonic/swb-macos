//! `XPath` 1.0 (<https://www.w3.org/TR/1999/REC-xpath-19991116/>) over a
//! document, for `document.evaluate()` (DOM §8,
//! <https://dom.spec.whatwg.org/#xpath>; ADR 0070).
//!
//! `parse.rs` turns an expression into an [`Expr`]; `eval.rs` evaluates it;
//! `version.rs` counts the changes of a document for the iterators of the
//! results. Where Chromium departs from `XPath` 1.0, this module follows
//! Chromium (measured in version 148, `tools/probes/dom-xpath.json`):
//!
//! - In an HTML document a name without a prefix means the HTML namespace,
//!   and the names of HTML elements match without case (also with a prefix
//!   for that namespace); in an XML document it means no namespace and the
//!   case counts. The name of an attribute is lowercased for the attributes
//!   of HTML elements in an HTML document. `*` and a name match elements
//!   (attributes on the `attribute` axis).
//! - A number becomes a string with six significant digits.
//! - The nodes of a set stay in the order in which the steps found them;
//!   [`NodeSet::sort`] gives the document order. A union is not sorted. The
//!   steps `//name` are `descendant::name`.
//! - `$name` is an empty string, and the `namespace` axis is empty.
//! - The root of an attribute is the attribute, `lang()` of an attribute is
//!   false, and `id()` looks in the document of its context node.
//!
//! Expressions come from pages: the nesting of an expression, its length and
//! the work of an evaluation are limited ([`Error::TooComplex`]).

mod eval;
mod parse;
mod version;

#[cfg(test)]
mod tests;

pub(crate) use version::TreeVersions;

use crate::tree::{Document, NodeId};

/// A compiled expression.
#[derive(Clone, Debug, PartialEq)]
pub struct XPath {
    expr: Expr,
}

/// Why an expression has no result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The text is no expression, or it calls an unknown function.
    #[error("the string is not a valid XPath expression")]
    Syntax,
    /// A prefix without a namespace.
    #[error("the expression contains unresolvable namespaces")]
    Namespace,
    /// A value that is not a node-set where one is needed.
    #[error("type conversion failed while evaluating the expression")]
    Conversion,
    /// A limit of swb.
    #[error("the expression is too complex")]
    TooComplex,
}

/// A node of a node-set. Attributes are no nodes of the arena.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum XNode {
    /// A node of the tree.
    Tree(NodeId),
    /// The attribute with this index of an element.
    Attribute(NodeId, usize),
}

/// The value of an expression.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// A node-set.
    Nodes(NodeSet),
    /// A string.
    String(String),
    /// A number.
    Number(f64),
    /// A boolean.
    Boolean(bool),
}

/// A set of nodes without duplicates.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NodeSet {
    /// The nodes, in the order in which they were found.
    pub nodes: Vec<XNode>,
    /// True if that is the document order.
    sorted: bool,
}

impl XPath {
    /// Compiles `text`; `resolve` gives the namespace of a prefix.
    ///
    /// # Errors
    ///
    /// The text is no valid expression, or it is too long or too deep.
    pub fn parse(
        text: &str,
        resolve: &mut dyn FnMut(&str) -> Option<String>,
    ) -> Result<XPath, Error> {
        parse::parse(text, resolve).map(|expr| XPath { expr })
    }

    /// Evaluates the expression for the context node `context`.
    ///
    /// # Errors
    ///
    /// A value had the wrong type, or the work was too much.
    pub fn evaluate(&self, doc: &Document, context: XNode) -> Result<Value, Error> {
        eval::evaluate(doc, &self.expr, context)
    }
}

/// An expression.
#[derive(Clone, Debug, PartialEq)]
enum Expr {
    Or(Vec<Expr>),
    And(Vec<Expr>),
    Union(Vec<Expr>),
    Compare(Comparison, Box<(Expr, Expr)>),
    Arithmetic(Operator, Box<(Expr, Expr)>),
    Negate(Box<Expr>),
    String(String),
    Number(f64),
    Call(Function, Vec<Expr>),
    Path(Box<Path>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Comparison {
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Modulo,
}

/// A location path, or a filter expression with the steps after it.
#[derive(Clone, Debug, PartialEq)]
struct Path {
    start: Start,
    steps: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq)]
enum Start {
    /// The context node.
    Context,
    /// The root of the tree of the context node.
    Root,
    /// The nodes of an expression that pass its predicates.
    Filter(Expr, Vec<Expr>),
}

#[derive(Clone, Debug, PartialEq)]
struct Step {
    axis: Axis,
    test: Test,
    predicates: Vec<Expr>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    Ancestor,
    AncestorOrSelf,
    Attribute,
    Child,
    Descendant,
    DescendantOrSelf,
    Following,
    FollowingSibling,
    Namespace,
    Parent,
    Preceding,
    PrecedingSibling,
    Itself,
}

/// A node test.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Test {
    /// `node()`.
    Any,
    Text,
    Comment,
    ProcessingInstruction(Option<String>),
    /// `*`.
    AnyName,
    /// `prefix:*`: the namespace.
    InNamespace(String),
    /// `name`, or `prefix:name` with its namespace.
    Name(Option<String>, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Function {
    Last,
    Position,
    Count,
    Id,
    LocalName,
    NamespaceUri,
    Name,
    String,
    Concat,
    StartsWith,
    Contains,
    SubstringBefore,
    SubstringAfter,
    Substring,
    StringLength,
    NormalizeSpace,
    Translate,
    Boolean,
    Not,
    True,
    False,
    Lang,
    Number,
    Sum,
    Floor,
    Ceiling,
    Round,
}

/// The names of the functions with the least and the most arguments.
const FUNCTIONS: [(&str, Function, usize, usize); 27] = [
    ("last", Function::Last, 0, 0),
    ("position", Function::Position, 0, 0),
    ("count", Function::Count, 1, 1),
    ("id", Function::Id, 1, 1),
    ("local-name", Function::LocalName, 0, 1),
    ("namespace-uri", Function::NamespaceUri, 0, 1),
    ("name", Function::Name, 0, 1),
    ("string", Function::String, 0, 1),
    ("concat", Function::Concat, 2, usize::MAX),
    ("starts-with", Function::StartsWith, 2, 2),
    ("contains", Function::Contains, 2, 2),
    ("substring-before", Function::SubstringBefore, 2, 2),
    ("substring-after", Function::SubstringAfter, 2, 2),
    ("substring", Function::Substring, 2, 3),
    ("string-length", Function::StringLength, 0, 1),
    ("normalize-space", Function::NormalizeSpace, 0, 1),
    ("translate", Function::Translate, 3, 3),
    ("boolean", Function::Boolean, 1, 1),
    ("not", Function::Not, 1, 1),
    ("true", Function::True, 0, 0),
    ("false", Function::False, 0, 0),
    ("lang", Function::Lang, 1, 1),
    ("number", Function::Number, 0, 1),
    ("sum", Function::Sum, 1, 1),
    ("floor", Function::Floor, 1, 1),
    ("ceiling", Function::Ceiling, 1, 1),
    ("round", Function::Round, 1, 1),
];
