//! XML documents and `XMLSerializer` (ADR 0173): `createDocument()`,
//! `new Document()`, `createProcessingInstruction()` and the `xml*` members
//! of `Document`. `DOMParser` makes such documents from XML text (ADR
//! 0182); swb has no `CDATASection` nodes.

use swb_dom::{ElementData, NodeData, NodeId, QualName, XmlDocument};
use swb_js::{Gc, GenericData, Object, Tracer, Value};

use super::attrs::{self, validate_and_extract};
use super::dom_result;
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::state::{WebState, dom, dom_mut};

/// `new Document()`.
/// <https://dom.spec.whatwg.org/#dom-document-document>
pub(super) fn new_document(cx: &mut Cx<'_>) -> b::Result<Gc<Object>> {
    let kind = XmlDocument {
        content_type: "application/xml",
        plain: true,
    };
    let result = dom_mut(cx.rt)?.create_xml_document(kind);
    let document = dom_result(cx.rt, result)?;
    let realm = cx.realm();
    Ok(<WebState as b::Host>::wrap_node(cx.rt, realm, document)?)
}

/// `DOMImplementation.createDocument()`.
/// <https://dom.spec.whatwg.org/#dom-domimplementation-createdocument>
pub(super) fn create_document(
    cx: &mut Cx<'_>,
    namespace: Option<String>,
    qualified_name: &str,
    doctype: Option<NodeId>,
) -> b::Result<NodeId> {
    let kind = XmlDocument::for_namespace(namespace.as_deref().unwrap_or_default());
    let name = if qualified_name.is_empty() {
        None
    } else {
        let parts = validate_and_extract(namespace, qualified_name, false)?;
        Some(QualName::new(
            parts.prefix.map(Into::into),
            swb_dom::Namespace::from(parts.namespace.unwrap_or_default()),
            swb_dom::LocalName::from(parts.local),
        ))
    };
    let result = dom_mut(cx.rt)?.create_xml_document(kind);
    let document = dom_result(cx.rt, result)?;
    if let Some(doctype) = doctype {
        let result = dom_mut(cx.rt)?.append_child(document, doctype);
        dom_result(cx.rt, result)?;
    }
    if let Some(name) = name {
        let data = NodeData::Element(ElementData::new(name, Vec::new()));
        let result = dom_mut(cx.rt)?.create_node_in(document, data);
        let element = dom_result(cx.rt, result)?;
        let result = dom_mut(cx.rt)?.append_child(document, element);
        dom_result(cx.rt, result)?;
    }
    Ok(document)
}

/// True if `name` is an XML `Name` (letters outside ASCII are taken as
/// name characters without a look at the tables of the XML standard).
fn is_xml_name(name: &str) -> bool {
    let start = |c: char| c.is_ascii_alphabetic() || matches!(c, ':' | '_') || c >= '\u{c0}';
    name.chars().next().is_some_and(start)
        && name
            .chars()
            .all(|c| start(c) || c.is_ascii_digit() || matches!(c, '-' | '.' | '\u{b7}'))
}

/// `Document.createProcessingInstruction()`.
/// <https://dom.spec.whatwg.org/#dom-document-createprocessinginstruction>
pub(super) fn create_processing_instruction(
    cx: &mut Cx<'_>,
    document: NodeId,
    target: String,
    data: String,
) -> b::Result<NodeId> {
    let invalid = |message| Exception::dom("InvalidCharacterError", message);
    if !is_xml_name(&target) {
        return Err(invalid(format!(
            "The target provided ('{target}') is not a valid name."
        )));
    }
    if data.contains("?>") {
        return Err(invalid(format!(
            "The data provided ('{data}') contains '?>'."
        )));
    }
    let node = NodeData::ProcessingInstruction { target, data };
    let result = dom_mut(cx.rt)?.create_node_in(document, node);
    dom_result(cx.rt, result)
}

/// The data of an `XMLSerializer`: none.
struct SerializerData;

impl GenericData for SerializerData {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        0
    }
}

impl g::xml_serializer::XMLSerializerImpl for WebState {
    fn constructor(cx: &mut Cx<'_>) -> b::Result<Gc<Object>> {
        let data = cx.rt.alloc_host_data(SerializerData)?;
        Ok(cx.new_instance::<WebState>(data)?)
    }

    /// <https://w3c.github.io/DOM-Parsing/#dom-xmlserializer-serializetostring>.
    /// An `Attr` gives its value, escaped as text (measured).
    fn serialize_to_string(cx: &mut Cx<'_>, _this: Platform, root: Value) -> b::Result<String> {
        if cx.rt.implements(root, g::ATTR)
            && let Some((_, data)) = cx.rt.host_object(root)
            && let Value::Object(object) = root
        {
            let value = attrs::attr_value(cx.rt, Platform { object, data })?;
            let mut out = String::with_capacity(value.len());
            for c in value.chars() {
                match c {
                    '&' => out.push_str("&amp;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    c => out.push(c),
                }
            }
            return Ok(out);
        }
        let node = b::convert::node(cx.rt, root, g::NODE, "Node").map_err(|e| e.argument(0))?;
        Ok(swb_dom::to_xml(dom(cx.rt)?, node))
    }
}
