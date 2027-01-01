//! The conditions on the elements of inline SVG: `systemLanguage` and
//! `requiredExtensions`, and the choice of `switch` (SVG 2 §5.7,
//! <https://svgwg.org/svg2-draft/struct.html#ConditionalProcessing>).
//!
//! Chrome 159 (measured): `switch` renders its first element child whose
//! attributes pass, also if that child is no element that renders (an unknown one,
//! or one with `display: none`): then nothing shows. The attributes act on every
//! other element too. `requiredFeatures` does nothing.

use swb_dom::{Document, ElementData, NodeId};

/// The language of the user, without its region: that of `navigator.language`.
const LANGUAGE: &str = "en";

/// The namespaces of the languages that content of an SVG file can have.
const EXTENSIONS: [&str; 2] = [
    "http://www.w3.org/1999/xhtml",
    "http://www.w3.org/1998/Math/MathML",
];

/// True if the conditional processing attributes of `e` let it render.
pub(super) fn pass(e: &ElementData) -> bool {
    let languages = e.attr("systemLanguage");
    let extensions = e.attr("requiredExtensions");
    languages.is_none_or(|list| list.split(',').any(|tag| speaks(tag.trim())))
        && extensions.is_none_or(|list| {
            let mut names = list.split_ascii_whitespace().peekable();
            names.peek().is_some() && names.all(|name| EXTENSIONS.contains(&name))
        })
}

/// True if `tag` is the language of the user, in any region (Chrome 159 lets `en-AU` pass for
/// `en-GB`).
fn speaks(tag: &str) -> bool {
    let language = tag.split_once('-').map_or(tag, |(language, _)| language);
    language.eq_ignore_ascii_case(LANGUAGE)
}

/// The child that the `switch` element `node` renders.
pub(super) fn chosen_child(doc: &Document, node: NodeId) -> Option<NodeId> {
    doc.element_children(node)
        .find(|&child| doc.element(child).is_some_and(pass))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The index of the child that a `switch` with `children` renders.
    fn chosen(children: &str) -> Option<usize> {
        let doc = swb_dom::parse_html(&format!("<svg><switch>{children}</switch></svg>"));
        let is_switch = |&n: &NodeId| doc.element(n).is_some_and(|e| &*e.name.local == "switch");
        let switch = doc
            .descendants(NodeId::DOCUMENT)
            .find(is_switch)
            .expect("a switch");
        let chosen = chosen_child(&doc, switch)?;
        doc.element_children(switch)
            .position(|child| child == chosen)
    }

    #[test]
    fn a_switch_renders_the_first_child_that_passes() {
        assert_eq!(
            chosen("<g systemLanguage=hr /><g systemLanguage='fr, en-US' /><g />"),
            Some(1)
        );
        assert_eq!(
            chosen("<g systemLanguage='' /><g systemLanguage=eng /><g />"),
            Some(2)
        );
        assert_eq!(chosen("<g requiredExtensions='' /><foo />"), Some(1));
        assert_eq!(
            chosen(
                "<g requiredExtensions='http://www.w3.org/1999/xhtml x' /><g systemLanguage=hr />"
            ),
            None
        );
    }
}
