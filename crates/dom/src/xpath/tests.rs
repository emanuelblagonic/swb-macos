//! Tests of the parser and the evaluator that follow Chromium 148 where it departs from
//! `XPath` 1.0 (the values are rows of `tools/probes/dom-xpath.json`; the probe test
//! `crates/engine/tests/dom_xpath.rs` runs them in the page), and the tree versions.
//! The limits of hostile expressions are tests in `eval.rs`.

use super::{Error, NodeSet, Value, XNode, XPath};
use crate::{Document, NodeId, parse_html};

fn compile(text: &str) -> Result<XPath, Error> {
    XPath::parse(text, &mut |prefix| {
        (prefix == "h").then(|| "http://www.w3.org/1999/xhtml".to_owned())
    })
}

fn run(doc: &Document, context: XNode, text: &str) -> Value {
    compile(text)
        .unwrap_or_else(|e| panic!("{text}: {e}"))
        .evaluate(doc, context)
        .unwrap_or_else(|e| panic!("{text}: {e}"))
}

/// The `id` attributes (or the names) of the elements of a result, in the result's order.
fn ids(doc: &Document, value: &Value) -> Vec<String> {
    let Value::Nodes(NodeSet { nodes, .. }) = value else {
        panic!("not a node-set: {value:?}");
    };
    nodes
        .iter()
        .map(|node| match *node {
            XNode::Tree(node) => doc.element(node).map_or_else(
                || format!("#{}", node.index()),
                |e| {
                    e.id()
                        .map_or_else(|| e.name.local.to_string(), str::to_owned)
                },
            ),
            XNode::Attribute(element, index) => {
                let attribute = &doc.element(element).expect("an element").attributes()[index];
                format!("@{}", attribute.name.local)
            }
        })
        .collect()
}

fn found(doc: &Document, context: XNode, text: &str) -> Vec<String> {
    ids(doc, &run(doc, context, text))
}

fn root() -> XNode {
    XNode::Tree(NodeId::DOCUMENT)
}

#[test]
fn the_order_of_tokens_decides_between_names_and_operators() {
    let doc = parse_html("<div id=a><div id=b></div></div>");
    // `div` is a name at the start of a step and an operator after an operand.
    assert_eq!(found(&doc, root(), "//div/div"), ["b"]);
    assert_eq!(run(&doc, root(), "6 div 3 div 2"), Value::Number(1.0));
    assert_eq!(
        run(&doc, root(), "count(//div) mod 2 + 1"),
        Value::Number(1.0)
    );
}

#[test]
fn a_prefix_without_a_namespace_comes_before_a_later_syntax_error() {
    // Chromium reports the first problem of the text in the order of its tokens.
    for (text, expected) in [
        ("a:b:c", Error::Namespace),
        ("a:*:b", Error::Namespace),
        ("a:b/(", Error::Namespace),
        ("h:b:c", Error::Syntax),
        ("h:b/(", Error::Syntax),
        ("(", Error::Syntax),
    ] {
        assert_eq!(compile(text), Err(expected), "{text}");
    }
}

#[test]
fn the_prefix_of_a_step_is_resolved_after_those_of_its_predicates() {
    for (text, expected) in [
        ("a:b/c:d/a:e", "a c a"),
        ("a:*/c:*[a:x]", "a a c"),
        ("a:b[c:d[e:f]]/g:h", "e c a g"),
        ("(a:b)[c:d]/e:f", "a c e"),
        ("count(a:b | c:d) + count(e:f)", "a c e"),
    ] {
        let mut asked = Vec::new();
        let parsed = XPath::parse(text, &mut |prefix| {
            asked.push(prefix.to_owned());
            Some(format!("urn:{prefix}"))
        });
        assert!(parsed.is_ok(), "{text}");
        assert_eq!(asked.join(" "), expected, "{text}");
    }
}

#[test]
fn names_in_an_html_document_mean_the_html_namespace_without_case() {
    let doc = parse_html(
        "<div id=r><svg id=s><foreignObject id=f></foreignObject></svg><i id=i></i></div>",
    );
    let r = XNode::Tree(doc.get_element_by_id(NodeId::DOCUMENT, "r").unwrap());
    assert_eq!(found(&doc, r, "I | i"), ["i"]);
    assert_eq!(found(&doc, r, "//DIV"), ["r"]);
    // Without a prefix the SVG elements are not found, with the prefix only in exact case.
    assert_eq!(found(&doc, r, "svg"), Vec::<String>::new());
    assert_eq!(found(&doc, r, "//foreignObject"), Vec::<String>::new());
    let svg = |text: &str| {
        let parsed = XPath::parse(text, &mut |_| Some("http://www.w3.org/2000/svg".to_owned()));
        ids(&doc, &parsed.unwrap().evaluate(&doc, r).unwrap())
    };
    assert_eq!(svg("s:svg"), ["s"]);
    assert_eq!(svg("s:SVG"), Vec::<String>::new());
    assert_eq!(svg("//s:foreignObject"), ["f"]);
    assert_eq!(svg("//s:foreignobject"), Vec::<String>::new());
}

#[test]
fn names_in_an_xml_document_mean_no_namespace_and_exact_case() {
    let mut doc = Document::new();
    let xml = doc
        .parse_xml_document(
            r#"<r xmlns="urn:d"><A id="1"/><b xmlns="" id="2"/><B xmlns="" id="3"/></r>"#,
            "application/xml",
        )
        .unwrap();
    let at = XNode::Tree(xml);
    assert_eq!(found(&doc, at, "//b"), ["2"]);
    assert_eq!(found(&doc, at, "//B"), ["3"]);
    // `A` is in the namespace `urn:d`.
    assert_eq!(found(&doc, at, "//A"), Vec::<String>::new());
    assert_eq!(found(&doc, at, "//*[local-name()='A']"), ["1"]);
}

#[test]
fn an_attribute_name_is_lowercased_for_html_elements_only() {
    let doc = parse_html("<p id=a CLASS=b></p>");
    let p = XNode::Tree(doc.get_element_by_id(NodeId::DOCUMENT, "a").unwrap());
    assert_eq!(found(&doc, p, "@ID"), ["@id"]);
    assert_eq!(found(&doc, p, "@Class"), ["@class"]);
    // `self::*` and `descendant-or-self::*` do not find an attribute: it is no element.
    let attribute = XNode::Attribute(doc.get_element_by_id(NodeId::DOCUMENT, "a").unwrap(), 0);
    assert_eq!(found(&doc, attribute, "self::*"), Vec::<String>::new());
    assert_eq!(found(&doc, attribute, "self::node()"), ["@id"]);
    // The root of an attribute is the attribute.
    assert_eq!(found(&doc, attribute, "/"), ["@id"]);
}

#[test]
fn a_union_over_many_contexts_is_in_document_order() {
    let doc = parse_html("<div id=r><p id=p1><i id=i1></i></p><p id=p2><i id=i2></i></p></div>");
    let all = found(&doc, root(), "//*");
    let position = |id: &str| all.iter().position(|a| a == id).unwrap();
    assert!(position("p1") < position("i1") && position("i1") < position("p2"));
    // `//` before a positional predicate keeps the meaning of the two steps.
    assert_eq!(found(&doc, root(), "//i[1]"), ["i1", "i2"]);
    let first = ["html", "head", "r", "p1", "i1", "i2"].map(String::from);
    assert_eq!(found(&doc, root(), "//*[position()=1]"), first);
}

#[test]
fn number_trims_the_whitespace_that_chromium_trims() {
    let doc = parse_html("");
    for (text, expected) in [
        ("number('\u{b}1\u{c}')", 1.0),
        ("number('\u{2028}1\u{3000}')", 1.0),
        ("number('\u{2003}1')", 1.0),
        ("number('\u{a0}1')", f64::NAN),
        ("number('\u{85}1')", f64::NAN),
        ("number('\u{1c}1')", f64::NAN),
        ("number('\u{feff}1')", f64::NAN),
    ] {
        let Value::Number(x) = run(&doc, root(), text) else {
            panic!("{text}");
        };
        assert!(
            x == expected || (x.is_nan() && expected.is_nan()),
            "{text}: {x}"
        );
    }
}

#[test]
fn round_keeps_the_sign_of_zero() {
    let doc = parse_html("");
    for (text, negative) in [
        ("round(-0)", true),
        ("round(-0.2)", true),
        ("round(0.2)", false),
    ] {
        let Value::Number(x) = run(&doc, root(), text) else {
            panic!("{text}");
        };
        assert_eq!((x, x.is_sign_negative()), (0.0, negative), "{text}");
    }
}

#[test]
fn id_looks_in_the_document_of_a_detached_node() {
    let mut doc = parse_html("<p id=in>x</p>");
    let detached = doc.create_node_in(
        NodeId::DOCUMENT,
        crate::NodeData::Element(crate::ElementData::new(
            crate::QualName::new(None, crate::ns!(html), "div".into()),
            Vec::new(),
        )),
    );
    let detached = XNode::Tree(detached.unwrap());
    assert_eq!(found(&doc, detached, "id('in')"), ["in"]);
}

#[test]
fn the_version_of_a_document_grows_with_the_changes_of_its_tree_only() {
    let mut doc = parse_html("<p id=a>x</p>");
    let p = doc.get_element_by_id(NodeId::DOCUMENT, "a").unwrap();
    // The count starts with the first request.
    assert_eq!(doc.tree_version(NodeId::DOCUMENT), 0);
    doc.set_attribute(
        p,
        &crate::QualName::new(None, crate::ns!(), "k".into()),
        "v",
    )
    .unwrap();
    let after_attribute = doc.tree_version(NodeId::DOCUMENT);
    assert!(after_attribute > 0);
    let text = doc.children(p).next().unwrap();
    doc.append_data(text, "y").unwrap();
    let after_text = doc.tree_version(NodeId::DOCUMENT);
    assert!(after_text > after_attribute);
    // Quiet changes (the CSSOM's `style`) and changes of another document do not count.
    doc.quiet_tree_versions(true);
    doc.set_attribute(
        p,
        &crate::QualName::new(None, crate::ns!(), "style".into()),
        "a:b",
    )
    .unwrap();
    doc.quiet_tree_versions(false);
    assert_eq!(doc.tree_version(NodeId::DOCUMENT), after_text);
    let other = doc.parse_xml_document("<r/>", "application/xml").unwrap();
    let r = doc.children(other).next().unwrap();
    let before = doc.tree_version(other);
    doc.set_attribute(
        r,
        &crate::QualName::new(None, crate::ns!(), "k".into()),
        "v",
    )
    .unwrap();
    assert_eq!(doc.tree_version(NodeId::DOCUMENT), after_text);
    assert_eq!(doc.tree_version(other), before + 1);
}
