//! The nodes of a parsed XML document (ADR 0069): `DOMParser` with an XML
//! type. `xml/parse.rs` gives the events; this module makes an XML
//! document of the arena from them.
//!
//! A document that is not well-formed has the nodes before its first
//! error and one `parsererror` element that reports the error, as in
//! Chromium 148 (probe cases of `tools/probes/dom-xml-parser.json`): the
//! first child of the document element, or the child of an HTML `body` in
//! an `html` element when the document has no element yet. The HTML
//! Standard wants a document with only a `parsererror` element of
//! another namespace; pages look for the element by its name, and get it
//! in both shapes.
//! <https://html.spec.whatwg.org/multipage/dynamic-markup-insertion.html#dom-domparser-parsefromstring>
//!
//! The scripts of the document never run: every HTML `script` element is
//! "already started", as in the documents of the HTML parser of
//! `DOMParser`. A CDATA section is a `CDATASection` node (`xml.rs`).

use html5ever::{LocalName, QualName, local_name, ns};

use super::XmlDocument;
use super::parse::{Declaration, Event, Failure, OverLimit, Room, parse, parse_fragment};
use crate::mutation::{DomError, data_bytes};
use crate::tree::{Attribute, Document, ElementData, NodeData, NodeId};

/// Why [`Document::parse_xml_fragment`] gives no fragment.
#[derive(Debug, PartialEq, Eq)]
pub enum XmlFragmentError {
    /// The text is not well-formed in the scope.
    Malformed,
    /// The nodes do not fit the limits of the arena.
    Limit(DomError),
}

/// The `style` attribute of the `parsererror` element (Chrome's value).
const ERROR_STYLE: &str = "display: block; white-space: pre; border: 2px solid #c77; \
     padding: 0 1em 0 1em; margin: 1em; background-color: #fdd; color: black";
/// The `style` attribute of the element with the message.
const MESSAGE_STYLE: &str = "font-family:monospace;font-size:12px";
/// The text of the two headings of the report.
const HEADINGS: [&str; 2] = [
    "This page contains the following errors:",
    "Below is a rendering of the page up to the first error.",
];
/// The nodes of a report: `html`, `body`, `parsererror`, and three
/// elements with one text node each.
const REPORT_NODES: usize = 9;
/// More than the bytes of the names and attributes of a report.
const REPORT_BYTES: usize = 512;

/// A node to make: its data, and whether it is a `CDATASection`.
type Built = (NodeData, bool);

/// The node of an event; `None` for the end of an element.
fn node_data(event: Event) -> Option<Built> {
    let cdata = matches!(event, Event::Cdata(_));
    let data = match event {
        Event::Doctype {
            name,
            public_id,
            system_id,
        } => NodeData::Doctype {
            name,
            public_id,
            system_id,
        },
        Event::Start { name, attrs } => {
            let mut element = ElementData::new(name, attrs);
            element.script_already_started = element.is_html_named(&local_name!("script"));
            NodeData::Element(element)
        }
        Event::End => return None,
        Event::Text(text) | Event::Cdata(text) => NodeData::Text(text),
        Event::Comment(text) => NodeData::Comment(text),
        Event::Instruction { target, data } => NodeData::ProcessingInstruction { target, data },
    };
    Some((data, cdata))
}

/// True for the data of an HTML `template` element.
fn is_template(data: &NodeData) -> bool {
    matches!(data, NodeData::Element(e) if e.is_html_named(&local_name!("template")))
}

/// The text of a report: Chrome's form, with swb's message.
fn report_text(failure: &Failure) -> String {
    format!(
        "error on line {} at column {}: {}\n",
        failure.line, failure.column, failure.message
    )
}

impl Document {
    /// Parses `text` as an XML document of the type `content_type` into a
    /// new XML document node of the arena and returns it. A text that is
    /// not well-formed gives a document with a `parsererror` element (see
    /// the module docs).
    ///
    /// # Errors
    ///
    /// [`DomError::NodeLimit`] or [`DomError::ByteLimit`] if the nodes do
    /// not fit the limits of the arena. Nothing is added then.
    pub fn parse_xml_document(
        &mut self,
        text: &str,
        content_type: &str,
    ) -> Result<NodeId, DomError> {
        Ok(self
            .parse_xml(text, content_type, true)?
            .expect("a document with a report is always made"))
    }

    /// [`parse_xml_document`](Self::parse_xml_document) for the response of
    /// an `XMLHttpRequest`: `None`, and nothing added, for a text that is
    /// not well-formed.
    ///
    /// # Errors
    ///
    /// As [`parse_xml_document`](Self::parse_xml_document).
    pub fn parse_xml_response(
        &mut self,
        text: &str,
        content_type: &str,
    ) -> Result<Option<NodeId>, DomError> {
        self.parse_xml(text, content_type, false)
    }

    /// The parse of both: with `report`, an error document for a text
    /// that is not well-formed, else `None`.
    fn parse_xml(
        &mut self,
        text: &str,
        content_type: &str,
        report: bool,
    ) -> Result<Option<NodeId>, DomError> {
        let limits = self.limits();
        let room = Room {
            nodes: limits.max_nodes.saturating_sub(self.len()),
            bytes: limits.max_text_bytes.saturating_sub(self.text_bytes()),
        };
        let parsed = parse(text, room).map_err(|over| match over {
            OverLimit::Nodes => DomError::NodeLimit(limits.max_nodes),
            OverLimit::Bytes => DomError::ByteLimit(limits.max_text_bytes),
        })?;
        if parsed.failure.is_some() && !report {
            return Ok(None);
        }
        let report = parsed.failure.as_ref().map(report_text);
        let nodes: Vec<Option<Built>> = parsed.events.into_iter().map(node_data).collect();
        let count = nodes.iter().flatten().count();
        let bytes: usize = nodes
            .iter()
            .flatten()
            .map(|(data, _)| data_bytes(data))
            .sum();
        // Each HTML template has its contents, and the first one makes
        // the inert document of the contents.
        let templates = nodes
            .iter()
            .flatten()
            .filter(|(data, _)| is_template(data))
            .count();
        let count = count + templates + usize::from(templates > 0);
        let (report_nodes, report_bytes) = match &report {
            Some(text) => (REPORT_NODES, REPORT_BYTES + text.len()),
            None => (0, 0),
        };
        self.check_room(1 + count + report_nodes, bytes + report_bytes)?;
        let kind = XmlDocument {
            content_type: content_type.to_owned(),
            plain: false,
        };
        let document = self.create_xml_document(kind)?;
        let declaration = parsed.declaration;
        if declaration != Declaration::default() {
            self.xml_declarations.insert(
                document,
                super::XmlDeclaration {
                    version: true,
                    encoding: declaration.encoding,
                    standalone: declaration.standalone,
                },
            );
        }
        let root = self.build_xml(document, nodes, false);
        if let Some(text) = report {
            self.report_xml_error(document, root, text);
        }
        Ok(Some(document))
    }

    /// Parses `text` as the content of the element whose scope has the
    /// namespace declarations `scope` (the prefix, empty for the default
    /// namespace, and the namespace) and returns a new document fragment
    /// of the document `owner` with its nodes: the XML fragment parsing
    /// of `innerHTML`, `outerHTML` and `insertAdjacentHTML` in an XML
    /// document. The scripts of the fragment never run.
    /// <https://w3c.github.io/DOM-Parsing/#dfn-fragment-parsing-algorithm>
    ///
    /// # Errors
    ///
    /// [`XmlFragmentError::Malformed`] if the text is not well-formed in
    /// that scope, [`XmlFragmentError::Limit`] if it does not fit the
    /// limits of the arena. Nothing is added then.
    pub fn parse_xml_fragment(
        &mut self,
        text: &str,
        owner: NodeId,
        scope: &[(String, String)],
    ) -> Result<NodeId, XmlFragmentError> {
        let limits = self.limits();
        let room = Room {
            nodes: limits.max_nodes.saturating_sub(self.len()),
            bytes: limits.max_text_bytes.saturating_sub(self.text_bytes()),
        };
        let parsed = parse_fragment(text, room, scope).map_err(|over| {
            XmlFragmentError::Limit(match over {
                OverLimit::Nodes => DomError::NodeLimit(limits.max_nodes),
                OverLimit::Bytes => DomError::ByteLimit(limits.max_text_bytes),
            })
        })?;
        if parsed.failure.is_some() {
            return Err(XmlFragmentError::Malformed);
        }
        let nodes: Vec<Option<Built>> = parsed.events.into_iter().map(node_data).collect();
        let bytes: usize = nodes
            .iter()
            .flatten()
            .map(|(data, _)| data_bytes(data))
            .sum();
        let templates = nodes
            .iter()
            .flatten()
            .filter(|(data, _)| is_template(data))
            .count();
        let count = nodes.iter().flatten().count() + templates + usize::from(templates > 0);
        self.check_room(1 + count, bytes)
            .map_err(XmlFragmentError::Limit)?;
        let fragment = self
            .create_node_in(owner, NodeData::DocumentFragment)
            .map_err(XmlFragmentError::Limit)?;
        self.build_xml(fragment, nodes, true);
        Ok(fragment)
    }

    /// Makes the nodes of `nodes` (`None` ends an element) in `document`,
    /// whose room was checked. The document element, if there is one. It
    /// is linked into the document when it is complete, or at the end if
    /// its end tag is missing. With `fragment`, `document` is a document
    /// fragment: every top node is linked at once.
    fn build_xml(
        &mut self,
        document: NodeId,
        nodes: Vec<Option<Built>>,
        fragment: bool,
    ) -> Option<NodeId> {
        let mut open: Vec<NodeId> = Vec::new();
        let mut root = None;
        for data in nodes {
            let Some((data, cdata)) = data else {
                if let (Some(element), true) = (open.pop(), open.is_empty())
                    && !fragment
                {
                    self.insert(element, document, None, false);
                }
                continue;
            };
            let element = matches!(data, NodeData::Element(_));
            // The children of an HTML template go to its contents, which
            // have another node document.
            // <https://html.spec.whatwg.org/multipage/xhtml.html#parsing-xhtml-documents>
            let parent = open.last().map(|&parent| {
                let contents = self.element(parent).and_then(|e| e.template_contents);
                contents.unwrap_or(parent)
            });
            let owner = self.node_document(parent.unwrap_or(document));
            let node = self.push_node(data, owner);
            if cdata {
                self.mark_cdata_section(node);
            }
            match parent {
                Some(parent) => self.link(parent, node, None),
                None if fragment => self.link(document, node, None),
                None if element => root = Some(node),
                None => self.insert(node, document, None, false),
            }
            if element {
                open.push(node);
            }
        }
        if let Some(&unclosed) = open.first()
            && !fragment
        {
            self.insert(unclosed, document, None, false);
        }
        root
    }

    /// Adds the `parsererror` element with `text` to `document`: before
    /// the first child of the document element `root`, or in a new HTML
    /// `html` and `body`.
    fn report_xml_error(&mut self, document: NodeId, root: Option<NodeId>, text: String) {
        let element = |doc: &mut Document, local: &str, style: Option<&str>| {
            let name = QualName::new(None, ns!(html), LocalName::from(local));
            let style = style.map(|value| Attribute {
                name: QualName::new(None, ns!(), local_name!("style")),
                value: value.to_owned(),
            });
            let data = ElementData::new(name, style.into_iter().collect());
            doc.push_node(NodeData::Element(data), document)
        };
        let error = element(self, "parsererror", Some(ERROR_STYLE));
        let [first, last] = HEADINGS.map(str::to_owned);
        let parts = [
            ("h3", None, first),
            ("div", Some(MESSAGE_STYLE), text),
            ("h3", None, last),
        ];
        for (local, style, text) in parts {
            let part = element(self, local, style);
            let text = self.push_node(NodeData::Text(text), document);
            self.link(part, text, None);
            self.link(error, part, None);
        }
        if let Some(root) = root {
            let before = self.node(root).first_child;
            self.insert(error, root, before, false);
        } else {
            let html = element(self, "html", None);
            let body = element(self, "body", None);
            self.link(body, error, None);
            self.link(html, body, None);
            self.insert(html, document, None, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::to_xml;
    use crate::mutation::DomError;
    use crate::tree::{Document, Limits, NodeData, NodeId};

    fn parsed(doc: &mut Document, text: &str) -> NodeId {
        doc.parse_xml_document(text, "text/xml")
            .expect("the document fits")
    }

    /// The XML text of the document of `text`.
    fn round_trip(text: &str) -> String {
        let mut doc = Document::new();
        let document = parsed(&mut doc, text);
        to_xml(&doc, document)
    }

    #[test]
    fn a_document_has_the_nodes_of_its_text() {
        for (text, want) in [
            ("<a/>", "<a/>"),
            ("<a b='1'>x<b/>y</a>", "<a b=\"1\">x<b/>y</a>"),
            (
                "<!-- c --><?p d?><!DOCTYPE a><a/><!-- e -->",
                "<!-- c --><?p d?><!DOCTYPE a><a/><!-- e -->",
            ),
            (
                "<p:a xmlns:p='urn:p' xmlns='urn:d'><b p:c='1'/></p:a>",
                "<p:a xmlns:p=\"urn:p\" xmlns=\"urn:d\"><b p:c=\"1\"/></p:a>",
            ),
            ("<a><![CDATA[1 < 2]]></a>", "<a><![CDATA[1 < 2]]></a>"),
        ] {
            assert_eq!(round_trip(text), want, "{text}");
        }
    }

    #[test]
    fn the_document_is_an_xml_document_of_its_type() {
        let mut doc = Document::new();
        let document = doc.parse_xml_document("<a/>", "image/svg+xml").unwrap();
        let kind = doc.xml_document(document).unwrap();
        assert_eq!((&*kind.content_type, kind.plain), ("image/svg+xml", false));
        let root = doc.children(document).next().unwrap();
        assert_eq!(doc.node_document(root), document);
        assert!(doc.is_in_xml_document(root));
    }

    #[test]
    fn an_error_is_reported_in_the_document() {
        let style = super::ERROR_STYLE;
        let report = |message: &str| {
            format!(
                "<parsererror xmlns=\"http://www.w3.org/1999/xhtml\" style=\"{style}\"><h3>This page \
                 contains the following errors:</h3><div style=\"font-family:monospace;font-size:12px\">\
                 {message}\n</div><h3>Below is a rendering of the page up to the first error.</h3>\
                 </parsererror>"
            )
        };
        // In the document element, before its children.
        let message =
            "error on line 1 at column 11: the end tag of a does not match the start tag of b";
        assert_eq!(
            round_trip("<a><b></a>"),
            format!("<a>{}<b/></a>", report(message))
        );
        // Without a document element: in `html` and `body`.
        let text = round_trip("");
        let message = "error on line 1 at column 1: the document is empty";
        let inner = report(message).replace(" xmlns=\"http://www.w3.org/1999/xhtml\"", "");
        assert_eq!(
            text,
            format!("<html xmlns=\"http://www.w3.org/1999/xhtml\"><body>{inner}</body></html>")
        );
        // After a complete document element.
        let text = round_trip("<a>x</a><b/>");
        assert!(text.starts_with("<a><parsererror ") && text.ends_with("</parsererror>x</a>"));
    }

    #[test]
    fn scripts_of_the_document_never_run() {
        let mut doc = Document::new();
        let text = "<html xmlns='http://www.w3.org/1999/xhtml'><script>x</script><script xmlns='urn:x'/></html>";
        let document = parsed(&mut doc, text);
        let html = doc.children(document).next().unwrap();
        let started: Vec<bool> = doc
            .children(html)
            .map(|n| doc.element(n).unwrap().script_already_started)
            .collect();
        assert_eq!(started, [true, false]);
    }

    #[test]
    fn the_children_of_a_template_are_its_contents() {
        let mut doc = Document::new();
        let text = "<html xmlns='http://www.w3.org/1999/xhtml'><template><p>x<template>y</template></p>\
                    </template><template xmlns='urn:x'><q/></template></html>";
        let before = doc.len();
        let document = parsed(&mut doc, text);
        // 8 nodes of the text, the document, two contents, one inert document.
        assert_eq!(doc.len() - before, 12);
        let html = doc.children(document).next().unwrap();
        let [template, other] = doc.children(html).collect::<Vec<_>>()[..] else {
            panic!("html has two children");
        };
        assert_eq!(doc.children(template).count(), 0);
        let contents = doc.element(template).unwrap().template_contents.unwrap();
        let inert = doc.node_document(contents);
        assert_ne!(inert, document);
        // The inert document of an XML document is an XML document.
        assert!(doc.xml_document(inert).is_some_and(|kind| kind.plain));
        let p = doc.children(contents).next().unwrap();
        assert_eq!(doc.node_document(p), inert);
        let inner = doc.children(p).nth(1).unwrap();
        assert_eq!(doc.node_document(inner), inert);
        let inner_contents = doc.element(inner).unwrap().template_contents.unwrap();
        assert_eq!(doc.node_document(inner_contents), inert);
        assert_eq!(doc.children(inner_contents).count(), 1);
        // An element `template` of another namespace is a plain element.
        assert_eq!(doc.children(other).count(), 1);
        assert_eq!(doc.node_document(other), document);
    }

    #[test]
    fn a_document_over_the_limits_adds_nothing() {
        let limits = Limits {
            max_nodes: 20,
            max_text_bytes: 1 << 20,
        };
        let mut doc = Document::with_limits(limits);
        let before = doc.len();
        let many = format!("<a>{}</a>", "<b/>".repeat(30));
        assert_eq!(
            doc.parse_xml_document(&many, "text/xml"),
            Err(DomError::NodeLimit(20))
        );
        assert_eq!(doc.len(), before);
        // A report needs its nodes too.
        let some = format!("<a>{}", "<b/>".repeat(12));
        assert_eq!(
            doc.parse_xml_document(&some, "text/xml"),
            Err(DomError::NodeLimit(20))
        );
        assert_eq!(doc.len(), before);
        let limits = Limits {
            max_nodes: 1000,
            max_text_bytes: 100,
        };
        let mut doc = Document::with_limits(limits);
        let long = format!("<a>{}</a>", "x".repeat(200));
        assert_eq!(
            doc.parse_xml_document(&long, "text/xml"),
            Err(DomError::ByteLimit(100))
        );
        assert_eq!(doc.len(), 1);
        let document = parsed(&mut doc, "<a>short</a>");
        assert!(matches!(doc.node(document).data, NodeData::Document));
    }

    #[test]
    fn deep_and_wide_documents_are_built_without_recursion() {
        let mut doc = Document::new();
        let depth = super::super::parse::MAX_DEPTH;
        let deep = format!("{}{}", "<a>".repeat(depth), "</a>".repeat(depth));
        let document = parsed(&mut doc, &deep);
        let mut node = doc.children(document).next();
        let mut levels = 0;
        while let Some(n) = node {
            levels += 1;
            node = doc.children(n).next();
        }
        assert_eq!(levels, depth);
        let wide = format!("<a>{}</a>", "<b/>".repeat(5000));
        let document = parsed(&mut doc, &wide);
        let root = doc.children(document).next().unwrap();
        assert_eq!(doc.children(root).count(), 5000);
    }
}
