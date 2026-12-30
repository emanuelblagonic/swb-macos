//! `document.evaluate()`, `XPathEvaluator`, `XPathExpression` and
//! `XPathResult` (DOM §8, <https://dom.spec.whatwg.org/#xpath>; ADR 0070)
//! over [`swb_dom::xpath`].
//!
//! A result keeps node ids, not wrappers: an expression can find every node
//! of a page and the script then looks at one. The ids are those of the
//! arena at the evaluation, so the result belongs to that document also when
//! its nodes or the context node move to another one: `wrap_node` follows
//! the moves, and an arena lives as long as the runtime. The attributes of a result
//! are `Attr` objects from the start, because a later change of the element
//! moves their places. The messages are Chromium's (measured in version
//! 148, `tools/probes/dom-xpath.json`).

use std::rc::Rc;

use swb_dom::xpath::{Error, NodeSet, Value as XValue, XNode, XPath};
use swb_dom::{NodeData, NodeId};
use swb_js::{Gc, GenericData, Object, Runtime, ScriptError, Tracer, Value, VmError, VmResult};

use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::dom::{attrs, node_name};
use crate::generated as g;
use crate::generated::types::XPathNSResolver;
use crate::state::{WebState, dom};

/// The result types of `XPathResult`.
const ANY: u16 = 0;
const NUMBER: u16 = 1;
const STRING: u16 = 2;
const BOOLEAN: u16 = 3;
const UNORDERED_ITERATOR: u16 = 4;
const ORDERED_ITERATOR: u16 = 5;
const UNORDERED_SNAPSHOT: u16 = 6;
const ORDERED_SNAPSHOT: u16 = 7;
const ANY_NODE: u16 = 8;
const FIRST_NODE: u16 = 9;

/// The most bytes that one expression can hold.
const MAX_HELD: usize = 64 << 20;

/// The host data of an `XPathEvaluator`: none.
struct EvaluatorData;

impl GenericData for EvaluatorData {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        0
    }
}

/// The host data of an `XPathExpression`: the compiled expression and the
/// bytes that it holds.
struct ExpressionData(Rc<XPath>, usize);

impl GenericData for ExpressionData {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        self.1
    }
}

/// A node of a result.
#[derive(Clone, Copy)]
enum Found {
    Node(NodeId),
    Attr(Gc<Object>),
}

/// The value of a result, converted to its type.
enum Answer {
    Number(f64),
    String(String),
    Boolean(bool),
    Nodes(Vec<Found>),
}

/// The host data of an `XPathResult`.
struct ResultData {
    kind: u16,
    answer: Answer,
    /// The next node of an iterator.
    next: usize,
    /// The document node of the context node, and its tree version at the
    /// evaluation: an iterator is invalid after a change of that tree.
    tree: NodeId,
    version: u64,
    /// The document whose arena the ids are of, with its document node, which
    /// never moves.
    word: u64,
}

impl GenericData for ResultData {
    fn host_word(&self) -> Option<u64> {
        Some(self.word)
    }

    fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Answer::Nodes(nodes) = &self.answer
            && let Some((document, _)) = b::word_parts(self.word)
        {
            for node in nodes {
                match node {
                    Found::Node(node) => tracer.note_word(b::word_of(document, *node)),
                    Found::Attr(object) => tracer.object(*object),
                }
            }
        }
    }

    fn heap_size(&self) -> usize {
        match &self.answer {
            Answer::Nodes(nodes) => nodes.capacity() * size_of::<Found>(),
            Answer::String(text) => text.capacity(),
            _ => 0,
        }
    }
}

/// The exception of an error of the expression `text`.
fn exception(error: Error, text: &str) -> Exception {
    match error {
        Error::Syntax => Exception::dom(
            "SyntaxError",
            format!("The string '{text}' is not a valid XPath expression."),
        ),
        Error::Namespace => Exception::dom(
            "NamespaceError",
            format!("The string '{text}' contains unresolvable namespaces."),
        ),
        Error::Conversion => Exception::dom(
            "SyntaxError",
            "Type conversion failed while evaluating the expression.",
        ),
        Error::TooComplex => {
            Exception::dom("NotSupportedError", "The XPath expression is too complex.")
        }
    }
}

/// Calls the resolver for `prefix`. An exception of the page's function or
/// of the getter of its `lookupNamespaceURI` is reported, and the prefix
/// then has no namespace (measured, case `api`).
fn look_up(rt: &mut Runtime, resolver: Gc<Object>, prefix: &str) -> VmResult<Option<String>> {
    let object = Value::Object(resolver);
    let (function, this) = if rt.callable(object)? {
        (object, Value::Undefined)
    } else {
        let key = rt.key_from_str("lookupNamespaceURI")?;
        let thrown = match rt.get_key(object, key) {
            Ok(function) => return call_resolver(rt, resolver, function, object, prefix),
            Err(VmError::Throw(value)) => value,
            Err(VmError::Raise { kind, message }) => Value::Object(rt.new_error(kind, &message)?),
            Err(other) => return Err(other),
        };
        b::keep(rt, thrown);
        crate::errors::report_value(rt, thrown)?;
        return Ok(None);
    };
    call_resolver(rt, resolver, function, this, prefix)
}

/// Calls `function` of the resolver with `this` for `prefix`.
fn call_resolver(
    rt: &mut Runtime,
    resolver: Gc<Object>,
    function: Value,
    this: Value,
    prefix: &str,
) -> VmResult<Option<String>> {
    if !rt.callable(function)? {
        return Ok(None);
    }
    b::keep(rt, function);
    let prefix = b::to_js::string(rt, prefix)?;
    b::keep(rt, prefix);
    match rt.call_function(function, this, &[prefix]) {
        Ok(result) if result.is_nullish() => Ok(None),
        Ok(result) => {
            b::keep(rt, result);
            Ok(b::convert::dom_string(rt, result).ok())
        }
        Err(ScriptError::Terminated(termination)) => Err(VmError::Terminated(termination)),
        Err(ScriptError::Internal(error)) => Err(VmError::Internal(error)),
        Err(error) => {
            let site = crate::errors::Site::named("an XPath namespace resolver");
            crate::errors::report_callback(rt, resolver, &site, &error)?;
            Ok(None)
        }
    }
}

/// The namespaces of `prefixes`, in order; the first prefix without one is
/// a `NamespaceError` and the resolver is not asked for the later ones.
fn look_up_all(
    rt: &mut Runtime,
    resolver: XPathNSResolver,
    prefixes: &[String],
    text: &str,
    held: &mut usize,
) -> b::Result<Vec<String>> {
    let mut namespaces = Vec::with_capacity(prefixes.len());
    for prefix in prefixes {
        let Some(namespace) = look_up(rt, resolver.0, prefix)? else {
            return Err(exception(Error::Namespace, text));
        };
        *held += namespace.len();
        if *held > MAX_HELD {
            return Err(exception(Error::TooComplex, text));
        }
        namespaces.push(namespace);
    }
    Ok(namespaces)
}

/// Compiles `text`; also the bytes that the expression holds.
///
/// The page's resolver never runs inside the parser: it can compile again,
/// and the frames of the recursive parser in each level would overflow the
/// native stack. A first pass finds the prefixes, a second one gets their
/// namespaces.
fn compile(
    rt: &mut Runtime,
    text: &str,
    resolver: Option<XPathNSResolver>,
) -> b::Result<(XPath, usize)> {
    let mut prefixes = Vec::new();
    let parsed = XPath::parse(text, &mut |prefix| {
        prefixes.push(prefix.to_owned());
        resolver.as_ref().map(|_| String::new())
    });
    // A node of the tree for a few characters of the text.
    let mut held = text.len().saturating_mul(32);
    let xpath = match (resolver, parsed) {
        (Some(resolver), Ok(_)) if !prefixes.is_empty() => {
            let mut namespaces = std::collections::VecDeque::with_capacity(prefixes.len());
            for namespace in look_up_all(rt, resolver, &prefixes, text, &mut held)? {
                namespaces.push_back(namespace);
            }
            XPath::parse(text, &mut |_| namespaces.pop_front())
        }
        // The prefixes before a syntax error are looked up too (measured).
        (Some(resolver), Err(Error::Syntax)) if !prefixes.is_empty() => {
            look_up_all(rt, resolver, &prefixes, text, &mut held)?;
            Err(Error::Syntax)
        }
        (_, parsed) => parsed,
    };
    xpath
        .map(|xpath| (xpath, held))
        .map_err(|error| exception(error, text))
}

/// The context node of an evaluation: a node of the document, or an `Attr`
/// with an owner.
fn context(rt: &Runtime, value: Value, argument: usize) -> b::Result<XNode> {
    let wrong = || Exception::NotOfType("Node".into()).argument(argument);
    if !rt.implements(value, g::NODE) {
        return Err(wrong());
    }
    if rt.implements(value, g::ATTR)
        && let Some((_, data)) = rt.host_object(value)
        && let Value::Object(object) = value
    {
        let attr = attrs::data_of(rt, Platform { object, data })?;
        let owner = attr.owner.ok_or_else(wrong)?;
        let attributes = dom(rt)?.element(owner).map_or(&[][..], |e| e.attributes());
        let index = attributes
            .iter()
            .position(|a| a.name.ns == attr.name.ns && a.name.local == attr.name.local);
        return index
            .map(|index| XNode::Attribute(owner, index))
            .ok_or_else(wrong);
    }
    let node = b::convert::node(rt, value, g::NODE, "Node").map_err(|e| e.argument(argument))?;
    let data = &dom(rt)?.node(node).data;
    match data {
        NodeData::Doctype { .. } | NodeData::DocumentFragment | NodeData::ShadowRoot(_) => {
            Err(Exception::dom(
                "NotSupportedError",
                format!(
                    "The node provided is '{}', which is not a valid context node type.",
                    node_name(data)
                ),
            ))
        }
        _ => Ok(XNode::Tree(node)),
    }
}

/// Runs `f` in the document of the context node `value`, which can be another
/// one than that of the evaluator.
fn with_context<T>(
    rt: &mut Runtime,
    value: Value,
    argument: usize,
    f: impl FnOnce(&mut Runtime, XNode) -> b::Result<T>,
) -> b::Result<T> {
    let Value::Object(object) = value else {
        return Err(Exception::NotOfType("Node".into()).argument(argument));
    };
    let entered = crate::state::enter_object(rt, object)?;
    let result = context(rt, value, argument).and_then(|node| f(rt, node));
    crate::state::leave(rt, entered);
    result
}

/// The nodes of a set for a result object.
fn found(rt: &mut Runtime, realm: u32, set: NodeSet) -> b::Result<Vec<Found>> {
    let mut out = Vec::with_capacity(set.nodes.len());
    for node in set.nodes {
        out.push(match node {
            XNode::Tree(node) => Found::Node(node),
            XNode::Attribute(element, index) => {
                let attributes = dom(rt)?
                    .element(element)
                    .map(swb_dom::ElementData::attributes);
                let Some(attribute) = attributes.and_then(|list| list.get(index)) else {
                    continue;
                };
                let name = attribute.name.clone();
                let object = attrs::attr_object(rt, realm, element, &name)?;
                b::keep(rt, Value::Object(object));
                Found::Attr(object)
            }
        });
    }
    Ok(out)
}

/// Evaluates a compiled expression for the node into a new `XPathResult`.
/// <https://dom.spec.whatwg.org/#dom-xpathevaluatorbase-evaluate>
fn evaluate(
    rt: &mut Runtime,
    realm: u32,
    xpath: &XPath,
    text: &str,
    node: XNode,
    kind: u16,
) -> b::Result<Gc<Object>> {
    let value = xpath
        .evaluate(dom(rt)?, node)
        .map_err(|error| exception(error, text))?;
    let tree = match node {
        XNode::Tree(node) | XNode::Attribute(node, _) => dom(rt)?.node_document(node),
    };
    rt.check_time()?;
    let kind = match kind {
        ANY | 10.. => match value {
            XValue::Number(_) => NUMBER,
            XValue::String(_) => STRING,
            XValue::Boolean(_) => BOOLEAN,
            XValue::Nodes(_) => UNORDERED_ITERATOR,
        },
        kind => kind,
    };
    let answer = match (kind, value) {
        (NUMBER, value) => {
            let number = value.to_number(dom(rt)?);
            Answer::Number(number.map_err(|error| exception(error, text))?)
        }
        (STRING, value) => {
            let string = value.to_text(dom(rt)?);
            Answer::String(string.map_err(|error| exception(error, text))?)
        }
        (BOOLEAN, value) => Answer::Boolean(value.to_boolean()),
        (_, XValue::Nodes(mut set)) => {
            if matches!(kind, ORDERED_ITERATOR | ORDERED_SNAPSHOT | FIRST_NODE) {
                set.sort(dom(rt)?);
            }
            if matches!(kind, ANY_NODE | FIRST_NODE) {
                set.nodes.truncate(1);
            }
            Answer::Nodes(found(rt, realm, set)?)
        }
        _ => {
            return Err(Exception::type_error(
                "The result is not a node set, and therefore cannot be converted to the desired type.",
            ));
        }
    };
    rt.check_time()?;
    let data = ResultData {
        kind,
        answer,
        next: 0,
        tree,
        // Only an iterator reads the version: asking for it starts the count
        // of the arena's changes.
        version: if matches!(kind, UNORDERED_ITERATOR | ORDERED_ITERATOR) {
            dom(rt)?.tree_version(tree)
        } else {
            0
        },
        word: b::word_of(crate::state::document_key(rt)?, NodeId::DOCUMENT),
    };
    let data = rt.alloc_host_data(data)?;
    Ok(rt.new_host_object(realm, g::X_PATH_RESULT, data)?)
}

/// `evaluate()` of a `Document` or an `XPathEvaluator`.
pub(crate) fn evaluate_text(
    cx: &mut Cx<'_>,
    text: &str,
    context_node: Value,
    resolver: Option<XPathNSResolver>,
    kind: u16,
) -> b::Result<Gc<Object>> {
    // The type of the node comes before the text (measured).
    with_context(cx.rt, context_node, 1, |_, _| Ok(()))?;
    let (xpath, _) = compile(cx.rt, text, resolver)?;
    // The resolver can have changed the DOM.
    let realm = cx.realm();
    with_context(cx.rt, context_node, 1, |rt, node| {
        evaluate(rt, realm, &xpath, text, node, kind)
    })
}

/// `createExpression()` of a `Document` or an `XPathEvaluator`.
pub(crate) fn create_expression(
    cx: &mut Cx<'_>,
    text: &str,
    resolver: Option<XPathNSResolver>,
) -> b::Result<Gc<Object>> {
    let (xpath, held) = compile(cx.rt, text, resolver)?;
    let data = cx
        .rt
        .alloc_host_data(ExpressionData(Rc::new(xpath), held))?;
    let realm = cx.realm();
    Ok(cx.rt.new_host_object(realm, g::X_PATH_EXPRESSION, data)?)
}

/// `createNSResolver()`: the node itself.
pub(crate) fn create_ns_resolver(cx: &Cx<'_>, node: Value) -> b::Result<Gc<Object>> {
    match node {
        Value::Object(object) if cx.rt.implements(node, g::NODE) => Ok(object),
        _ => Err(Exception::NotOfType("Node".into()).argument(0)),
    }
}

impl g::x_path_evaluator::XPathEvaluatorImpl for WebState {
    fn constructor(cx: &mut Cx<'_>) -> b::Result<Gc<Object>> {
        let data = cx.rt.alloc_host_data(EvaluatorData)?;
        Ok(cx.new_instance::<WebState>(data)?)
    }

    fn create_expression(
        cx: &mut Cx<'_>,
        _this: Platform,
        expression: String,
        resolver: Option<XPathNSResolver>,
    ) -> b::Result<Gc<Object>> {
        create_expression(cx, &expression, resolver)
    }

    fn create_ns_resolver(
        cx: &mut Cx<'_>,
        _this: Platform,
        node_resolver: Value,
    ) -> b::Result<Gc<Object>> {
        create_ns_resolver(cx, node_resolver)
    }

    fn evaluate(
        cx: &mut Cx<'_>,
        _this: Platform,
        expression: String,
        context_node: Value,
        resolver: Option<XPathNSResolver>,
        type_: u16,
        _result: Option<Gc<Object>>,
    ) -> b::Result<Gc<Object>> {
        evaluate_text(cx, &expression, context_node, resolver, type_)
    }
}

impl g::x_path_expression::XPathExpressionImpl for WebState {
    fn evaluate(
        cx: &mut Cx<'_>,
        this: Platform,
        context_node: Value,
        type_: u16,
        _result: Option<Gc<Object>>,
    ) -> b::Result<Gc<Object>> {
        let xpath = Rc::clone(&b::glue::generic_data::<ExpressionData>(cx.rt, this)?.0);
        let realm = cx.realm();
        with_context(cx.rt, context_node, 0, |rt, node| {
            evaluate(rt, realm, &xpath, "", node, type_)
        })
    }
}

fn data(rt: &Runtime, this: Platform) -> b::Result<&ResultData> {
    b::glue::generic_data::<ResultData>(rt, this)
}

/// The nodes of a result of one of the types `kinds`.
fn nodes<'a>(rt: &'a Runtime, this: Platform, kinds: &[u16], name: &str) -> b::Result<&'a [Found]> {
    let data = data(rt, this)?;
    match &data.answer {
        Answer::Nodes(nodes) if kinds.contains(&data.kind) => Ok(nodes),
        _ => Err(wrong_type(name)),
    }
}

fn wrong_type(name: &str) -> Exception {
    Exception::type_error(format!("The result type is not {name}."))
}

/// The object of a node of a result.
fn object_of(cx: &mut Cx<'_>, found: Option<Found>) -> b::Result<Option<Gc<Object>>> {
    let realm = cx.realm();
    Ok(match found {
        None => None,
        Some(Found::Attr(object)) => Some(object),
        Some(Found::Node(node)) => Some(<WebState as b::Host>::wrap_node(cx.rt, realm, node)?),
    })
}

/// True for an iterator whose document changed.
fn is_invalid(rt: &Runtime, this: Platform) -> b::Result<bool> {
    let data = data(rt, this)?;
    Ok(matches!(data.kind, UNORDERED_ITERATOR | ORDERED_ITERATOR)
        && data.version != dom(rt)?.tree_version(data.tree))
}

impl g::x_path_result::XPathResultImpl for WebState {
    fn result_type(cx: &mut Cx<'_>, this: Platform) -> b::Result<u16> {
        Ok(data(cx.rt, this)?.kind)
    }

    fn number_value(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        match data(cx.rt, this)?.answer {
            Answer::Number(x) => Ok(x),
            _ => Err(wrong_type("a number")),
        }
    }

    fn string_value(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        match &data(cx.rt, this)?.answer {
            Answer::String(text) => Ok(text.clone()),
            _ => Err(wrong_type("a string")),
        }
    }

    fn boolean_value(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        match data(cx.rt, this)?.answer {
            Answer::Boolean(value) => Ok(value),
            _ => Err(wrong_type("a boolean")),
        }
    }

    fn single_node_value(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        let nodes = nodes(cx.rt, this, &[ANY_NODE, FIRST_NODE], "a single node")?;
        let first = nodes.first().copied();
        object_of(cx, first)
    }

    fn invalid_iterator_state(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        is_invalid(cx.rt, this)
    }

    fn snapshot_length(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        let kinds = [UNORDERED_SNAPSHOT, ORDERED_SNAPSHOT];
        let nodes = nodes(cx.rt, this, &kinds, "a snapshot")?;
        Ok(u32::try_from(nodes.len()).unwrap_or(u32::MAX))
    }

    fn iterate_next(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        let kinds = [UNORDERED_ITERATOR, ORDERED_ITERATOR];
        let next = data(cx.rt, this)?.next;
        let node = nodes(cx.rt, this, &kinds, "an iterator")?
            .get(next)
            .copied();
        if is_invalid(cx.rt, this)? {
            return Err(Exception::dom(
                "InvalidStateError",
                "The document has mutated since the result was returned.",
            ));
        }
        if node.is_some()
            && let swb_js::HostData::Generic(handle) = this.data
        {
            let data = cx.rt.heap_mut().generic_mut::<ResultData>(handle);
            data.map_err(VmError::from)?.next += 1;
        }
        object_of(cx, node)
    }

    fn snapshot_item(cx: &mut Cx<'_>, this: Platform, index: u32) -> b::Result<Option<Gc<Object>>> {
        let kinds = [UNORDERED_SNAPSHOT, ORDERED_SNAPSHOT];
        let nodes = nodes(cx.rt, this, &kinds, "a snapshot")?;
        let node = nodes.get(index as usize).copied();
        object_of(cx, node)
    }
}
