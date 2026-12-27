//! XML documents of the arena (`DOMImplementation.createDocument()`,
//! `new Document()`, `DOMParser`, `XMLHttpRequest`; ADR 0069), their
//! `CDATASection` nodes, the XML serialization of `XMLSerializer`
//! (`xml/serialize.rs`) and the XML parser of `DOMParser` (`xml/parse.rs`,
//! `xml/build.rs`). The main document of the arena is always an HTML
//! document.
//!
//! A `CDATASection` is a text node ([`NodeData::Text`]) in the set of the
//! arena: every algorithm of text nodes applies to it, and the few places
//! that tell the two apart (the node type and name, the interface, the XML
//! serialization, equality, cloning, a node filter) ask
//! [`Document::is_cdata_section`].

mod build;
mod parse;
mod serialize;

pub use build::XmlFragmentError;
pub use serialize::to_xml;

use crate::mutation::DomError;
use crate::tree::{Document, NodeData, NodeId};

/// What an XML document is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XmlDocument {
    /// Its content type: `application/xml` for the documents of scripts
    /// (`application/xhtml+xml` or `image/svg+xml` for the namespaces that
    /// `createDocument` knows); that of `DOMParser`'s type or of the
    /// response of `XMLHttpRequest` for parsed ones, as the server wrote
    /// it (without parameters).
    pub content_type: String,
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
            content_type: content_type.to_owned(),
            plain: false,
        }
    }
}

/// What `xmlVersion`, `xmlEncoding` and `xmlStandalone` of a document say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct XmlDeclaration {
    /// True if `xmlVersion` is `"1.0"`; false for `null` (an HTML document
    /// that no script set).
    pub version: bool,
    /// The `encoding` of the declaration of a parsed document.
    pub encoding: Option<String>,
    /// `xmlStandalone`.
    pub standalone: bool,
}

/// True if `name` is an XML `Name` (XML 1.0 section 2.3), as the DOM
/// standard's "valid" names of `createProcessingInstruction`.
/// <https://www.w3.org/TR/xml/#NT-Name>
pub fn is_xml_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(parse::is_name_start) && chars.all(parse::is_name_char)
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
    pub fn xml_document(&self, document: NodeId) -> Option<&XmlDocument> {
        self.xml_documents.get(&document)
    }

    /// True if the node document of `node` is an XML document.
    pub fn is_in_xml_document(&self, node: NodeId) -> bool {
        !self.xml_documents.is_empty() && self.xml_documents.contains_key(&self.node_document(node))
    }

    /// What `xmlVersion`, `xmlEncoding` and `xmlStandalone` of the document
    /// node `document` say. An XML document has the version `1.0`; an HTML
    /// document has none until a script sets it.
    pub fn xml_declaration(&self, document: NodeId) -> XmlDeclaration {
        self.xml_declarations
            .get(&document)
            .cloned()
            .unwrap_or_else(|| XmlDeclaration {
                version: self.xml_documents.contains_key(&document),
                ..XmlDeclaration::default()
            })
    }

    /// The setters of `xmlVersion` (`true` for `"1.0"`) and `xmlStandalone`.
    pub fn set_xml_declaration(&mut self, document: NodeId, version: bool, standalone: bool) {
        let mut declaration = self.xml_declaration(document);
        declaration.version = version;
        declaration.standalone = standalone;
        self.xml_declarations.insert(document, declaration);
    }

    /// True if `node` is a `CDATASection` (a text node of the set).
    pub fn is_cdata_section(&self, node: NodeId) -> bool {
        !self.cdata_sections.is_empty() && self.cdata_sections.contains(&node)
    }

    /// Makes a detached `CDATASection` node with `data` in the document of
    /// `document`.
    /// <https://dom.spec.whatwg.org/#dom-document-createcdatasection>
    ///
    /// # Errors
    ///
    /// The node and byte limits.
    pub fn create_cdata_section(
        &mut self,
        document: NodeId,
        data: String,
    ) -> Result<NodeId, DomError> {
        let node = self.create_node_in(document, NodeData::Text(data))?;
        self.cdata_sections.insert(node);
        Ok(node)
    }

    /// Makes `node`, a new detached text node, a `CDATASection` (the
    /// result of `splitText` on a `CDATASection`).
    pub fn mark_cdata_section(&mut self, node: NodeId) {
        self.cdata_sections.insert(node);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new XML document with a `CDATASection` `data` in an element `r`.
    fn with_cdata(doc: &mut Document, data: &str) -> (NodeId, NodeId, NodeId) {
        let xml = doc
            .create_xml_document(XmlDocument::for_namespace(""))
            .expect("a document fits");
        let name =
            html5ever::QualName::new(None, html5ever::ns!(), html5ever::LocalName::from("r"));
        let element = NodeData::Element(crate::tree::ElementData::new(name, Vec::new()));
        let root = doc.create_node_in(xml, element).expect("an element fits");
        doc.append_child(xml, root).expect("an element fits");
        let cdata = doc
            .create_cdata_section(xml, data.to_owned())
            .expect("a node fits");
        doc.append_child(root, cdata).expect("a child fits");
        (xml, root, cdata)
    }

    #[test]
    fn a_cdata_section_is_a_text_node_of_the_set() {
        let mut doc = Document::new();
        let (xml, root, cdata) = with_cdata(&mut doc, "a<b");
        assert!(doc.is_cdata_section(cdata));
        assert!(!doc.is_cdata_section(root));
        assert_eq!(doc.node(cdata).as_text(), Some("a<b"));
        assert_eq!(to_xml(&doc, xml), "<r><![CDATA[a<b]]></r>");
        // In an HTML serialization it is text.
        assert_eq!(crate::serialize::inner_html(&doc, root), "a&lt;b");
    }

    #[test]
    fn clones_equality_splits_and_normalize_keep_the_kind() {
        let mut doc = Document::new();
        let (xml, root, cdata) = with_cdata(&mut doc, "abcd");
        let copy = doc.clone_node(cdata, xml, false).expect("fits").root;
        assert!(doc.is_cdata_section(copy));
        assert!(doc.is_equal_node(copy, cdata));
        let text = doc
            .create_node_in(xml, NodeData::Text("abcd".to_owned()))
            .expect("fits");
        assert!(!doc.is_equal_node(text, cdata));
        let tail = doc.split_text(cdata, 2).expect("a split");
        assert!(doc.is_cdata_section(tail));
        assert_eq!(doc.children(root).count(), 2);
        // `normalize` neither merges nor removes a CDATA section.
        let empty = doc.create_cdata_section(xml, String::new()).expect("fits");
        doc.append_child(root, empty).expect("fits");
        doc.normalize(root).expect("normalizes");
        assert_eq!(doc.children(root).count(), 3);
        let before = doc.children(root).count();
        let plain = doc
            .create_node_in(xml, NodeData::Text("x".to_owned()))
            .expect("fits");
        doc.append_child(root, plain).expect("fits");
        doc.normalize(root).expect("normalizes");
        assert_eq!(doc.children(root).count(), before + 1);
        assert!(!doc.is_cdata_section(plain));
    }

    #[test]
    fn a_moved_cdata_section_stays_one() {
        let mut doc = Document::new();
        let (_, root, cdata) = with_cdata(&mut doc, "q");
        let mut other = Document::new();
        let copy = doc.copy_subtree(root, true);
        let placed = other
            .put_subtree(NodeId::DOCUMENT, copy)
            .expect("the other arena has room");
        let moved = other.children(placed.root).next().expect("a child");
        assert!(other.is_cdata_section(moved));
        // Taking the node out leaves a comment, which is not a section.
        let taken = doc.take_subtree(cdata);
        assert!(!doc.is_cdata_section(cdata));
        let placed = other
            .put_subtree(NodeId::DOCUMENT, taken)
            .expect("the other arena has room");
        assert!(other.is_cdata_section(placed.root));
    }

    #[test]
    fn declarations_default_to_the_kind_of_the_document() {
        let mut doc = Document::new();
        let xml = doc
            .create_xml_document(XmlDocument::for_namespace(""))
            .expect("fits");
        assert_eq!(
            doc.xml_declaration(xml),
            XmlDeclaration {
                version: true,
                encoding: None,
                standalone: false
            }
        );
        assert!(!doc.xml_declaration(NodeId::DOCUMENT).version);
        doc.set_xml_declaration(NodeId::DOCUMENT, true, true);
        let declaration = doc.xml_declaration(NodeId::DOCUMENT);
        assert!(declaration.version && declaration.standalone);
        let parsed = doc
            .parse_xml_document(
                "<?xml version='1.0' encoding='ISO-8859-1' standalone='yes'?><a/>",
                "text/xml",
            )
            .expect("fits");
        let declaration = doc.xml_declaration(parsed);
        assert_eq!(declaration.encoding.as_deref(), Some("ISO-8859-1"));
        assert!(declaration.standalone);
    }

    #[test]
    fn a_fragment_is_parsed_in_the_scope_of_its_context() {
        let mut doc = Document::new();
        let xml = doc
            .create_xml_document(XmlDocument::for_namespace(""))
            .expect("fits");
        let scope = vec![
            (String::new(), "urn:d".to_owned()),
            ("p".to_owned(), "urn:p".to_owned()),
        ];
        let fragment = doc
            .parse_xml_fragment("<a><p:b/></a>t<!--c--><![CDATA[x]]>", xml, &scope)
            .expect("well-formed in the scope");
        let kinds: Vec<String> = doc.children(fragment).map(|n| to_xml(&doc, n)).collect();
        assert_eq!(
            kinds,
            [
                "<a xmlns=\"urn:d\"><p:b xmlns:p=\"urn:p\"/></a>",
                "t",
                "<!--c-->",
                "<![CDATA[x]]>"
            ]
        );
        assert!(doc.is_in_xml_document(fragment));
        let first = doc.children(fragment).next().expect("a child");
        assert_eq!(doc.node_document(first), xml);
        let inner = doc.children(first).next().expect("a grandchild");
        assert_eq!(doc.node_document(inner), xml);
        // An unbound prefix, a stray end tag, an unclosed element, a
        // doctype and an entity of HTML are errors.
        for text in ["<q:a/>", "</a>", "<a>", "<!DOCTYPE a><a/>", "&nbsp;", "a<b"] {
            assert_eq!(
                doc.parse_xml_fragment(text, xml, &[]),
                Err(XmlFragmentError::Malformed),
                "{text}"
            );
        }
        // The text that closes the context cannot escape it.
        assert_eq!(
            doc.parse_xml_fragment("</r><r>", xml, &[]),
            Err(XmlFragmentError::Malformed)
        );
        let limited = Document::with_limits(crate::tree::Limits {
            max_nodes: 5,
            max_text_bytes: 1 << 20,
        });
        let mut limited = limited;
        let xml = limited
            .create_xml_document(XmlDocument::for_namespace(""))
            .expect("fits");
        let before = limited.len();
        let wide = "<b/>".repeat(20);
        assert!(matches!(
            limited.parse_xml_fragment(&wide, xml, &[]),
            Err(XmlFragmentError::Limit(_))
        ));
        assert_eq!(limited.len(), before);
    }
}
