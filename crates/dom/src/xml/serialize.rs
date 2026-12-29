//! The XML serialization of a node
//! (<https://w3c.github.io/DOM-Parsing/#xml-serialization>), as Chromium
//! does it (measured in version 148, `tools/probes/dom-xml.json`): void HTML elements end with
//! ` />`, other empty HTML elements have an end tag, and text that is not
//! well-formed is no error. The walk is iterative.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use html5ever::{QualName, ns};

use crate::serialize::is_void;
use crate::tree::{Attribute, Document, ElementData, NodeData, NodeId};

const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";

/// How many prefixes of one namespace a lookup tries; a namespace with more
/// that are all hidden gets a new prefix.
const MAX_CANDIDATES: usize = 64;

/// `node` and its subtree as XML (`XMLSerializer.serializeToString()`).
pub fn to_xml(doc: &Document, node: NodeId) -> String {
    let mut out = Writer {
        doc,
        out: String::new(),
        scopes: Scopes::default(),
    };
    out.scopes.declare("xml", XML_NS);
    let mut stack = vec![Step::Node(node, Rc::from(""))];
    while let Some(step) = stack.pop() {
        match step {
            Step::Node(node, inherited) => out.node(node, &inherited, &mut stack),
            Step::End { name, mark } => {
                if !name.is_empty() {
                    out.out.push_str("</");
                    out.out.push_str(&name);
                    out.out.push('>');
                }
                out.scopes.leave(mark);
            }
        }
    }
    out.out
}

/// Escapes text, or an attribute value.
fn escape(text: &str, attribute: bool, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\n' if attribute => out.push_str("&#10;"),
            '\t' if attribute => out.push_str("&#9;"),
            '\r' => out.push_str("&#13;"),
            c => out.push(c),
        }
    }
}

enum Step {
    /// A node, with the default namespace around it.
    Node(NodeId, Rc<str>),
    /// The end of an element (its name, or "" without an end tag) and of
    /// the scope of its declarations.
    End { name: String, mark: usize },
}

/// The namespace declarations in scope. An inner declaration of a prefix
/// hides the outer one.
#[derive(Default)]
struct Scopes {
    /// The declarations, the innermost last.
    log: Vec<(String, String)>,
    namespaces: HashMap<String, Vec<String>>,
    prefixes: HashMap<String, Vec<String>>,
}

impl Scopes {
    fn declare(&mut self, prefix: &str, namespace: &str) {
        self.log.push((prefix.to_owned(), namespace.to_owned()));
        let namespaces = self.namespaces.entry(prefix.to_owned()).or_default();
        namespaces.push(namespace.to_owned());
        let prefixes = self.prefixes.entry(namespace.to_owned()).or_default();
        prefixes.push(prefix.to_owned());
    }

    fn leave(&mut self, mark: usize) {
        while self.log.len() > mark {
            let Some((prefix, namespace)) = self.log.pop() else {
                return;
            };
            if let Some(list) = self.namespaces.get_mut(&prefix) {
                list.pop();
            }
            if let Some(list) = self.prefixes.get_mut(&namespace) {
                list.pop();
            }
        }
    }

    fn means(&self, prefix: &str, namespace: &str) -> bool {
        self.namespaces
            .get(prefix)
            .and_then(|list| list.last())
            .is_some_and(|ns| ns == namespace)
    }

    /// "Retrieve a preferred prefix string": `preferred` if it stands for
    /// `namespace`, else the last prefix that does.
    fn prefix(&self, namespace: &str, preferred: Option<&str>) -> Option<String> {
        if let Some(preferred) = preferred.filter(|p| self.means(p, namespace)) {
            return Some(preferred.to_owned());
        }
        let list = self.prefixes.get(namespace)?;
        let mut candidates = list.iter().rev().take(MAX_CANDIDATES);
        candidates.find(|p| self.means(p, namespace)).cloned()
    }
}

/// The declarations of one element while its start tag is written.
struct Tag {
    /// The prefixes that the element declares or uses.
    own: HashSet<String>,
    /// The number of the last `ns` prefix that the element got.
    generated: usize,
    text: String,
}

impl Tag {
    /// Writes a declaration of `prefix` (a new one if the element cannot
    /// take it) and returns the prefix.
    fn declare(&mut self, scopes: &mut Scopes, prefix: Option<&str>, namespace: &str) -> String {
        let prefix = match prefix.filter(|p| !self.own.contains(*p)) {
            Some(prefix) => prefix.to_owned(),
            None => loop {
                self.generated += 1;
                let prefix = format!("ns{}", self.generated);
                if !self.own.contains(&prefix) {
                    break prefix;
                }
            },
        };
        self.own.insert(prefix.clone());
        scopes.declare(&prefix, namespace);
        self.attribute(&format!("xmlns:{prefix}"), namespace);
        prefix
    }

    fn attribute(&mut self, name: &str, value: &str) {
        self.text.push(' ');
        self.text.push_str(name);
        self.text.push_str("=\"");
        escape(value, true, &mut self.text);
        self.text.push('"');
    }
}

/// True for an attribute that declares the default namespace.
fn is_default_declaration(name: &QualName) -> bool {
    name.ns == ns!(xmlns) && &*name.local == "xmlns"
}

struct Writer<'a> {
    doc: &'a Document,
    out: String,
    scopes: Scopes,
}

impl Writer<'_> {
    fn node(&mut self, node: NodeId, inherited: &Rc<str>, stack: &mut Vec<Step>) {
        let doc = self.doc;
        let Some(data) = doc.get(node).map(|n| &n.data) else {
            return;
        };
        match data {
            NodeData::Element(element) => self.element(node, element, inherited, stack),
            NodeData::Text(text) if doc.is_cdata_section(node) => {
                self.out.push_str("<![CDATA[");
                self.out.push_str(text);
                self.out.push_str("]]>");
            }
            NodeData::Text(text) => escape(text, false, &mut self.out),
            NodeData::Comment(text) => {
                self.out.push_str("<!--");
                self.out.push_str(text);
                self.out.push_str("-->");
            }
            NodeData::ProcessingInstruction { target, data } => {
                self.out.push_str("<?");
                self.out.push_str(target);
                self.out.push(' ');
                self.out.push_str(data);
                self.out.push_str("?>");
            }
            NodeData::Doctype {
                name,
                public_id,
                system_id,
            } => self.doctype(name, public_id, system_id),
            NodeData::Document | NodeData::DocumentFragment | NodeData::ShadowRoot(_) => {
                push_children(doc, node, inherited, stack);
            }
        }
    }

    fn doctype(&mut self, name: &str, public_id: &str, system_id: &str) {
        self.out.push_str("<!DOCTYPE ");
        self.out.push_str(name);
        if !public_id.is_empty() {
            self.out.push_str(" PUBLIC \"");
            self.out.push_str(public_id);
            self.out.push('"');
        } else if !system_id.is_empty() {
            self.out.push_str(" SYSTEM");
        }
        if !system_id.is_empty() {
            self.out.push_str(" \"");
            self.out.push_str(system_id);
            self.out.push('"');
        }
        self.out.push('>');
    }

    fn element(
        &mut self,
        node: NodeId,
        element: &ElementData,
        inherited: &Rc<str>,
        stack: &mut Vec<Step>,
    ) {
        let mark = self.scopes.log.len();
        let mut tag = Tag {
            own: HashSet::new(),
            generated: 0,
            text: String::new(),
        };
        let mut local_default = None;
        for Attribute { name, value } in element.attributes() {
            if is_default_declaration(name) {
                local_default = Some(&**value);
            } else if name.ns == ns!(xmlns) {
                self.scopes.declare(&name.local, value);
                tag.own.insert(name.local.to_string());
            }
        }

        let (local, namespace) = (&*element.name.local, &*element.name.ns);
        let prefix = element.name.prefix.as_deref().filter(|p| !p.is_empty());
        let mut inner = Rc::clone(inherited);
        // A default declaration of another namespace than the element's.
        let mut ignore_default = false;
        let mut written_default = None;
        let mut name = local.to_owned();
        if namespace == XML_NS {
            name = format!("xml:{local}");
        } else if *namespace != **inherited {
            // Without a prefix, an own default declaration goes before the
            // prefixes in scope (measured).
            let is_default = prefix.is_none() && local_default == Some(namespace);
            let found = self.scopes.prefix(namespace, prefix);
            if let Some(found) = found.filter(|_| !is_default) {
                name = format!("{found}:{local}");
                tag.own.insert(found);
                inner = local_default.map_or(inner, Rc::from);
            } else if let Some(prefix) = prefix.filter(|_| !namespace.is_empty()) {
                let prefix = tag.declare(&mut self.scopes, Some(prefix), namespace);
                name = format!("{prefix}:{local}");
                inner = local_default.map_or(inner, Rc::from);
            } else {
                inner = Rc::from(namespace);
                if local_default != Some(namespace) {
                    ignore_default = true;
                    written_default = Some(namespace);
                    tag.attribute("xmlns", namespace);
                }
            }
        }
        for Attribute { name, value } in element.attributes() {
            if (is_default_declaration(name) && ignore_default)
                || (name.ns == ns!()
                    && &*name.local == "xmlns"
                    && written_default == Some(&**value))
            {
                continue;
            }
            let written = self.attribute_name(name, &mut tag);
            tag.attribute(&written, value);
        }

        self.out.push('<');
        self.out.push_str(&name);
        self.out.push_str(&tag.text);
        let content = element.template_contents.unwrap_or(node);
        let empty = self.doc.children(content).next().is_none();
        if empty && (is_void(element) || !element.is_html()) {
            self.out
                .push_str(if element.is_html() { " />" } else { "/>" });
            self.scopes.leave(mark);
            return;
        }
        self.out.push('>');
        stack.push(Step::End { name, mark });
        push_children(self.doc, content, &inner, stack);
    }

    /// The qualified name of an attribute, whose namespace may need a
    /// declaration.
    fn attribute_name(&mut self, name: &QualName, tag: &mut Tag) -> String {
        let local = &name.local;
        if name.ns == ns!() {
            return local.to_string();
        }
        if name.ns == ns!(xmlns) {
            return if is_default_declaration(name) {
                "xmlns".to_owned()
            } else {
                format!("xmlns:{local}")
            };
        }
        let preferred = name.prefix.as_deref().filter(|p| !p.is_empty());
        let prefix = self.scopes.prefix(&name.ns, preferred);
        let prefix = prefix.unwrap_or_else(|| tag.declare(&mut self.scopes, preferred, &name.ns));
        format!("{prefix}:{local}")
    }
}

fn push_children(doc: &Document, parent: NodeId, inherited: &Rc<str>, stack: &mut Vec<Step>) {
    let first = stack.len();
    stack.extend(
        doc.children(parent)
            .map(|child| Step::Node(child, Rc::clone(inherited))),
    );
    if let Some(added) = stack.get_mut(first..) {
        added.reverse();
    }
}
