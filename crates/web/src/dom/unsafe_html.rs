//! `setHTMLUnsafe()`, `getHTML()` and `Document.parseHTMLUnsafe()` (HTML
//! §8.5, <https://html.spec.whatwg.org/multipage/dynamic-markup-insertion.html>;
//! ADR 0036 section 10): markup with declarative shadow roots.
//!
//! The setters parse as `innerHTML` does and then turn the `template`
//! elements with `shadowrootmode` into shadow roots
//! ([`swb_dom::Document::attach_declarative_roots`]). No other parser makes
//! declarative roots: not `innerHTML`, `insertAdjacentHTML()`, `DOMParser`,
//! and not the parser of the page (backlog). There is no sanitizer and no
//! Trusted Types: the arguments are plain strings.

use swb_dom::{NodeId, ShadowOptions};

use super::{dom_result, markup, shadow};
use crate::bindings::{self as b, Cx};
use crate::generated::types::GetHTMLOptions;
use crate::state::{dom, dom_mut};

/// Turns the declarative templates below `top` into shadow roots.
fn attach_roots(cx: &mut Cx<'_>, top: NodeId) -> b::Result<()> {
    let result = dom_mut(cx.rt)?.attach_declarative_roots(top);
    dom_result(cx.rt, result)?;
    if dom(cx.rt)?.has_shadow_state() {
        shadow::install_attention(cx.rt)?;
    }
    Ok(())
}

/// `setHTMLUnsafe()` of an element or a shadow root `target`, whose markup
/// is parsed in the context of `context` (the element itself, or the host of
/// a root).
/// <https://html.spec.whatwg.org/multipage/dynamic-markup-insertion.html#dom-element-sethtmlunsafe>
pub(super) fn set_html(
    cx: &mut Cx<'_>,
    target: NodeId,
    context: NodeId,
    html: &str,
) -> b::Result<()> {
    let fragment = markup::parse_in(cx, context, html)?;
    attach_roots(cx, fragment)?;
    markup::replace_with(cx, target, fragment)
}

/// `getHTML()` of an element or a shadow root.
/// <https://html.spec.whatwg.org/multipage/dynamic-markup-insertion.html#dom-element-gethtml>
pub(super) fn get_html(cx: &Cx<'_>, this: NodeId, options: GetHTMLOptions) -> b::Result<String> {
    let options = ShadowOptions {
        serializable: options.serializable_shadow_roots,
        roots: options.shadow_roots.into_iter().collect(),
    };
    let dom = dom(cx.rt)?;
    if dom.is_in_xml_document(this) {
        return Ok(markup::xml_children(dom, this));
    }
    Ok(swb_dom::html_with_roots(dom, this, &options))
}

/// `Document.parseHTMLUnsafe()`: a document of its own (the URL is
/// `about:blank`) whose scripts do not run.
/// <https://html.spec.whatwg.org/multipage/dynamic-markup-insertion.html#dom-parsehtmlunsafe>
pub(super) fn parse_document(cx: &mut Cx<'_>, html: &str) -> b::Result<NodeId> {
    let result = swb_dom::parse_document(dom_mut(cx.rt)?, html);
    let document = dom_result(cx.rt, result)?;
    attach_roots(cx, document)?;
    Ok(document)
}
