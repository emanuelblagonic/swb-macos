//! XML documents of the arena (`DOMImplementation.createDocument()`,
//! `new Document()`; ADR 0173) and the XML serialization of
//! `XMLSerializer` (`xml/serialize.rs`).
//!
//! `DOMParser` parses XML into such a document (`xml/parse.rs`,
//! `xml/build.rs`; ADR 0182). The main document of the arena is always
//! an HTML document.

mod build;
mod parse;
mod serialize;

pub use serialize::to_xml;

use crate::mutation::DomError;
use crate::tree::{Document, NodeData, NodeId};

/// What an XML document is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct XmlDocument {
    /// Its content type: `application/xml`, `application/xhtml+xml`,
    /// `image/svg+xml` or `text/xml`.
    pub content_type: &'static str,
    /// True for the document of `new Document()`, whose interface is
    /// `Document` and not `XMLDocument`.
    pub plain: bool,
}

impl XmlDocument {
    /// The document that `createDocument` makes for a namespace.
    /// <https://dom.spec.whatwg.org/#dom-domimplementation-createdocument>
    pub fn for_namespace(namespace: &str) -> XmlDocument {
        let content_type = match namespace {
            "http://www.w3.org/1999/xhtml" => "application/xhtml+xml",
            "http://www.w3.org/2000/svg" => "image/svg+xml",
            _ => "application/xml",
        };
        XmlDocument {
            content_type,
            plain: false,
        }
    }
}

impl Document {
    /// Makes an XML document node without children.
    ///
    /// # Errors
    ///
    /// The node limit.
    pub fn create_xml_document(&mut self, kind: XmlDocument) -> Result<NodeId, DomError> {
        let document = self.create_node(NodeData::Document)?;
        self.xml_documents.insert(document, kind);
        Ok(document)
    }

    /// The kind of the document node `document`, if it is an XML document.
    pub fn xml_document(&self, document: NodeId) -> Option<XmlDocument> {
        self.xml_documents.get(&document).copied()
    }

    /// True if the node document of `node` is an XML document.
    pub fn is_in_xml_document(&self, node: NodeId) -> bool {
        !self.xml_documents.is_empty() && self.xml_documents.contains_key(&self.node_document(node))
    }
}
