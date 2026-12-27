//! HTML serialization of a node (`outerHTML`) and of the children of a
//! node (`innerHTML`).
//!
//! Follows the HTML fragment serialization algorithm:
//! <https://html.spec.whatwg.org/multipage/parsing.html#serialising-html-fragments>.
//! The text of a `<noscript>` is written as it is if scripting is enabled
//! for the parent ([`Document::scripting_for`]), else it is escaped as
//! usual. Departure from the algorithm, as in Chromium (measured in
//! `tools/probes/web-dom-query.json`): the tag name of every element is its
//! qualified name (the algorithm uses the local name in the HTML, SVG and
//! `MathML` namespaces), a `pre` gets no extra line feed, and a processing
//! instruction ends with `?>` (the algorithm has `>`). The walk is
//! iterative, so a tree of any depth serializes.

use std::collections::HashSet;

use html5ever::{LocalName, local_name, ns};

use crate::tree::{Document, ElementData, NodeData, NodeId, ShadowRootData, ShadowRootMode};

/// Serializes `node` and its subtree as HTML (the value of `outerHTML`).
pub fn outer_html(doc: &Document, node: NodeId) -> String {
    serialize(doc, vec![Step::Node(node)], None)
}

/// Serializes the children of `node` as HTML (the value of `innerHTML`);
/// for a `template` element the children of its template contents.
pub fn inner_html(doc: &Document, node: NodeId) -> String {
    serialize(doc, children_steps(doc, node, None), None)
}

/// Which shadow roots `getHTML()` writes, as `<template shadowrootmode>`.
#[derive(Clone, Debug, Default)]
pub struct ShadowOptions {
    /// The roots with the serializable flag.
    pub serializable: bool,
    /// These roots too, serializable or not.
    pub roots: HashSet<NodeId>,
}

/// The value of `getHTML()` for an element or a shadow root: the children of
/// `node` as HTML, with the shadow roots that `options` name; the root of
/// `node` itself comes first. A void element gives "".
/// <https://html.spec.whatwg.org/multipage/dynamic-markup-insertion.html#dom-element-gethtml>
pub fn html_with_roots(doc: &Document, node: NodeId, options: &ShadowOptions) -> String {
    if doc.element(node).is_some_and(is_void) {
        return String::new();
    }
    serialize(doc, children_steps(doc, node, Some(options)), Some(options))
}

/// A step of the serialization walk.
enum Step {
    Node(NodeId),
    EndTag(String),
    /// The start tag of the `template` of a shadow root.
    Root(ShadowRootData),
}

/// The steps for the shadow root of `node` (if `options` names it) and for
/// its children, the first step last. A `template` has its contents as
/// children.
fn children_steps(doc: &Document, node: NodeId, options: Option<&ShadowOptions>) -> Vec<Step> {
    let content = doc
        .element(node)
        .and_then(|e| e.template_contents)
        .unwrap_or(node);
    let mut steps = Vec::new();
    let root = options.and_then(|options| {
        let root = doc.shadow_root(node)?;
        let data = *doc.shadow_root_data(root)?;
        let named = options.serializable && data.serializable || options.roots.contains(&root);
        named.then_some((root, data))
    });
    if let Some((root, data)) = root {
        steps.push(Step::Root(data));
        steps.extend(doc.children(root).map(Step::Node));
        steps.push(Step::EndTag("template".to_owned()));
    }
    steps.extend(doc.children(content).map(Step::Node));
    steps.reverse();
    steps
}

/// The start tag of a shadow root (the order of the attributes is
/// Chromium's, measured in `tools/probes/dom-view-members.json`).
fn root_tag(data: &ShadowRootData, out: &mut String) {
    out.push_str(match data.mode {
        ShadowRootMode::Open => "<template shadowrootmode=\"open\"",
        ShadowRootMode::Closed => "<template shadowrootmode=\"closed\"",
    });
    for (flag, name) in [
        (data.delegates_focus, "delegatesfocus"),
        (data.serializable, "serializable"),
        (data.clonable, "clonable"),
    ] {
        if flag {
            out.push_str(" shadowroot");
            out.push_str(name);
            out.push_str("=\"\"");
        }
    }
    out.push('>');
}

/// Runs the steps on a stack (the next step is the last).
fn serialize(doc: &Document, mut stack: Vec<Step>, options: Option<&ShadowOptions>) -> String {
    let mut out = String::new();
    while let Some(step) = stack.pop() {
        let id = match step {
            Step::EndTag(name) => {
                out.push_str("</");
                out.push_str(&name);
                out.push('>');
                continue;
            }
            Step::Root(data) => {
                root_tag(&data, &mut out);
                continue;
            }
            Step::Node(id) => id,
        };
        let Some(n) = doc.get(id) else {
            continue;
        };
        match &n.data {
            NodeData::Element(element) => {
                let name = tag_name(element);
                start_tag(element, &name, doc.is_value(id), &mut out);
                if is_void(element) {
                    continue;
                }
                stack.push(Step::EndTag(name));
                stack.append(&mut children_steps(doc, id, options));
            }
            NodeData::Text(text) => {
                let raw = doc.parent(id).is_some_and(|parent| {
                    doc.element(parent)
                        .is_some_and(|p| is_raw_text_parent(p, doc.scripting_for(parent)))
                });
                if raw {
                    out.push_str(text);
                } else {
                    escape(text, false, &mut out);
                }
            }
            NodeData::Comment(data) => {
                out.push_str("<!--");
                out.push_str(data);
                out.push_str("-->");
            }
            NodeData::ProcessingInstruction { target, data } => {
                out.push_str("<?");
                out.push_str(target);
                out.push(' ');
                out.push_str(data);
                // The standard has ">"; Chromium 148 writes "?>" (measured,
                // `tools/probes/dom-xml-documents.json`).
                out.push_str("?>");
            }
            NodeData::Doctype { name, .. } => {
                out.push_str("<!DOCTYPE ");
                out.push_str(name);
                out.push('>');
            }
            NodeData::Document | NodeData::DocumentFragment | NodeData::ShadowRoot(_) => {
                let first = stack.len();
                stack.extend(doc.children(id).map(Step::Node));
                stack[first..].reverse();
            }
        }
    }
    out
}

/// The tag name: the qualified name (Chromium; see the module
/// documentation).
fn tag_name(element: &ElementData) -> String {
    let name = &element.name;
    match &name.prefix {
        Some(prefix) => format!("{prefix}:{}", name.local),
        None => name.local.to_string(),
    }
}

fn start_tag(element: &ElementData, name: &str, is: Option<&LocalName>, out: &mut String) {
    out.push('<');
    out.push_str(name);
    // An `is` value without its attribute (`createElement` with the option, a
    // removed attribute) comes first (measured in Chromium 148).
    if let Some(is) = is.filter(|_| element.attr("is").is_none()) {
        out.push_str(" is=\"");
        escape(is, true, &mut *out);
        out.push('"');
    }
    for attr in element.attributes() {
        out.push(' ');
        let a = &attr.name;
        if a.ns == ns!(xml) {
            out.push_str("xml:");
        } else if a.ns == ns!(xmlns) && &*a.local != "xmlns" {
            out.push_str("xmlns:");
        } else if a.ns == ns!(xlink) {
            out.push_str("xlink:");
        } else if let Some(prefix) = a.prefix.as_ref().filter(|_| a.ns != ns!()) {
            out.push_str(prefix);
            out.push(':');
        }
        out.push_str(&a.local);
        out.push_str("=\"");
        escape(&attr.value, true, out);
        out.push('"');
    }
    out.push('>');
}

/// True for void elements, which have no end tag.
pub(crate) fn is_void(element: &ElementData) -> bool {
    element.is_html()
        && matches!(
            *element.local_name(),
            local_name!("area")
                | local_name!("base")
                | local_name!("basefont")
                | local_name!("bgsound")
                | local_name!("br")
                | local_name!("col")
                | local_name!("embed")
                | local_name!("frame")
                | local_name!("hr")
                | local_name!("img")
                | local_name!("input")
                | local_name!("keygen")
                | local_name!("link")
                | local_name!("meta")
                | local_name!("param")
                | local_name!("source")
                | local_name!("track")
                | local_name!("wbr")
        )
}

/// True for elements whose text is serialized without escaping (`noscript`
/// only with the scripting flag on).
fn is_raw_text_parent(element: &ElementData, scripting: bool) -> bool {
    element.is_html()
        && match *element.local_name() {
            local_name!("noscript") => scripting,
            local_name!("style")
            | local_name!("script")
            | local_name!("xmp")
            | local_name!("iframe")
            | local_name!("noembed")
            | local_name!("noframes")
            | local_name!("plaintext") => true,
            _ => false,
        }
}

/// Escapes text (or an attribute value).
fn escape(text: &str, attribute: bool, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '\u{A0}' => out.push_str("&nbsp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_html;

    fn outer(html: &str, id: &str) -> String {
        let doc = parse_html(html);
        outer_html(&doc, doc.element_by_id(id).expect("element"))
    }

    #[test]
    fn elements_text_and_attributes() {
        assert_eq!(
            outer(
                "<div id=d class='a\"b'>x &amp; <b>y</b><br>&nbsp;<!--c--></div>",
                "d"
            ),
            "<div id=\"d\" class=\"a&quot;b\">x &amp; <b>y</b><br>&nbsp;<!--c--></div>"
        );
    }

    #[test]
    fn noscript_text_is_raw_only_with_scripting() {
        let html = "<!DOCTYPE html><body><noscript id=n><p>a &amp; b</p></noscript>";
        let off = parse_html(html);
        let n = off.element_by_id("n").expect("noscript");
        assert_eq!(
            outer_html(&off, n),
            "<noscript id=\"n\"><p>a &amp; b</p></noscript>"
        );
        let on = crate::parse_html_with(html, true);
        let n = on.element_by_id("n").expect("noscript");
        // The text node holds the markup as text, written as it is.
        assert_eq!(
            outer_html(&on, n),
            "<noscript id=\"n\"><p>a &amp; b</p></noscript>"
        );
        let text = on.children(n).next().expect("text");
        assert_eq!(on.text_content(text), "<p>a &amp; b</p>");
    }

    #[test]
    fn raw_text_and_templates() {
        assert_eq!(
            outer(
                "<div id=d><style>a > b {}</style><template><p>t</p></template></div>",
                "d"
            ),
            "<div id=\"d\"><style>a > b {}</style><template><p>t</p></template></div>"
        );
    }

    #[test]
    fn inner_html_serializes_the_children() {
        let doc = parse_html("<div id=d><b>x</b>&amp;<template id=t><i>y</i></template></div>");
        let d = doc.element_by_id("d").expect("element");
        assert_eq!(
            inner_html(&doc, d),
            "<b>x</b>&amp;<template id=\"t\"><i>y</i></template>"
        );
        let t = doc.element_by_id("t").expect("element");
        assert_eq!(inner_html(&doc, t), "<i>y</i>");
    }

    #[test]
    fn a_deep_tree_serializes() {
        let depth = 100_000;
        let html = format!("{}x{}", "<span>".repeat(depth), "</span>".repeat(depth));
        let doc = parse_html(&html);
        let body = doc.body().expect("body");
        assert_eq!(inner_html(&doc, body).len(), html.len());
    }

    #[test]
    fn prefixed_elements_keep_the_prefix() {
        let mut doc = Document::new();
        let name = html5ever::QualName::new(Some("s".into()), ns!(svg), LocalName::from("g"));
        let e = doc
            .create_element(name, Vec::new())
            .expect("an element in a new arena");
        assert_eq!(outer_html(&doc, e), "<s:g></s:g>");
    }

    #[test]
    fn foreign_elements() {
        assert_eq!(
            outer("<svg id=s><use xlink:href='#x'/></svg>", "s"),
            "<svg id=\"s\"><use xlink:href=\"#x\"></use></svg>"
        );
    }
}
