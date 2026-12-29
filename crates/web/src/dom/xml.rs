//! XML documents and `XMLSerializer` (ADR 0069): `createDocument()`,
//! `new Document()`, `createProcessingInstruction()`, `createCDATASection()`
//! and the `xml*` members of `Document`. `DOMParser` and `XMLHttpRequest`
//! make such documents from XML text (`swb_dom::Document::parse_xml_document`).
//!
//! The standards: DOM §4.5 for the factories
//! (<https://dom.spec.whatwg.org/#interface-document>), DOM Parsing and
//! Serialization for `XMLSerializer`
//! (<https://w3c.github.io/DOM-Parsing/#the-xmlserializer-interface>). The
//! messages of the exceptions are Chromium's (measured in
//! `tools/probes/dom-xml.json`).

use swb_dom::{ElementData, NodeData, NodeId, QualName, XmlDocument};
use swb_js::{Gc, GenericData, Object, Tracer, Value};

use super::attrs::{self, validate_and_extract};
use super::dom_result;
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::state::{WebState, dom, dom_mut};

/// `new Document()`: an XML document of the interface `Document`.
/// <https://dom.spec.whatwg.org/#dom-document-document>
pub(super) fn new_document(cx: &mut Cx<'_>) -> b::Result<Gc<Object>> {
    let kind = XmlDocument {
        content_type: "application/xml".to_owned(),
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

/// `Document.createProcessingInstruction()`.
/// <https://dom.spec.whatwg.org/#dom-document-createprocessinginstruction>
pub(super) fn create_processing_instruction(
    cx: &mut Cx<'_>,
    document: NodeId,
    target: String,
    data: String,
) -> b::Result<NodeId> {
    let invalid = |message| Exception::dom("InvalidCharacterError", message);
    if !swb_dom::is_xml_name(&target) {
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

/// `Document.createCDATASection()`: "If this is an HTML document, then
/// throw a `NotSupportedError`", and an `InvalidCharacterError` for data
/// that contains `]]>`.
/// <https://dom.spec.whatwg.org/#dom-document-createcdatasection>
pub(super) fn create_cdata_section(
    cx: &mut Cx<'_>,
    document: NodeId,
    data: String,
) -> b::Result<NodeId> {
    if dom(cx.rt)?.xml_document(document).is_none() {
        return Err(Exception::dom(
            "NotSupportedError",
            "This operation is not supported for HTML documents.",
        ));
    }
    if data.contains("]]>") {
        return Err(Exception::dom(
            "InvalidCharacterError",
            "String cannot contain ']]>' since that is the end delimiter of a CData section.",
        ));
    }
    let result = dom_mut(cx.rt)?.create_cdata_section(document, data);
    dom_result(cx.rt, result)
}

/// `Document.xmlVersion`: `"1.0"` for an XML document, `null` for an HTML
/// document that no script gave a version.
pub(super) fn xml_version(cx: &mut Cx<'_>, document: NodeId) -> b::Result<Option<String>> {
    let declaration = dom(cx.rt)?.xml_declaration(document);
    Ok(declaration.version.then(|| "1.0".to_owned()))
}

/// The setter of `Document.xmlVersion`: only `"1.0"`.
pub(super) fn set_xml_version(
    cx: &mut Cx<'_>,
    document: NodeId,
    value: Option<String>,
) -> b::Result<()> {
    let value = value.unwrap_or_default();
    if value != "1.0" {
        return Err(Exception::dom(
            "NotSupportedError",
            format!("This document does not support the XML version '{value}'."),
        ));
    }
    let standalone = dom(cx.rt)?.xml_declaration(document).standalone;
    dom_mut(cx.rt)?.set_xml_declaration(document, true, standalone);
    Ok(())
}

/// `Document.xmlStandalone`.
pub(super) fn xml_standalone(cx: &mut Cx<'_>, document: NodeId) -> b::Result<bool> {
    Ok(dom(cx.rt)?.xml_declaration(document).standalone)
}

/// The setter of `Document.xmlStandalone`.
pub(super) fn set_xml_standalone(cx: &mut Cx<'_>, document: NodeId, value: bool) -> b::Result<()> {
    let version = dom(cx.rt)?.xml_declaration(document).version;
    dom_mut(cx.rt)?.set_xml_declaration(document, version, value);
    Ok(())
}

/// `Document.xmlEncoding`: the `encoding` of the XML declaration that the
/// document was parsed from.
pub(super) fn xml_encoding(cx: &mut Cx<'_>, document: NodeId) -> b::Result<Option<String>> {
    Ok(dom(cx.rt)?.xml_declaration(document).encoding)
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
