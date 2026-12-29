//! `Document` (DOM §4.5, <https://dom.spec.whatwg.org/#interface-document>)
//! with the tree accessors of HTML §3.1.4
//! (<https://html.spec.whatwg.org/multipage/dom.html#dom-tree-accessors>):
//! `title`, `body` and `head`; `readyState` and `currentScript`
//! (`scripts.rs`); the node factories, `importNode`, `adoptNode`,
//! `getElementById`, `referrer` and `defaultView`.
//!
//! Only the document of `NodeId::DOCUMENT` has a URL of its own and a
//! script state; the other documents of the arena (the inert documents of
//! template contents, `createHTMLDocument`, `DOMParser`) are UTF-8 and
//! `text/html`, have their own quirks mode, and are `about:blank` except
//! those of `DOMParser`, which have the URL of the window's document.
//! The queries, the document collections and `implementation` are here too.

use swb_dom::{
    Document, ElementData, NodeData, NodeId, QualName, QuirksMode, element_local_name_hyphen,
    local_name, ns,
};

use super::attrs::{self, validate_and_extract};
use super::lists::{self, DocCollection};
use super::{document_members as members, dom_result, string_replace_all};
use crate::bindings::{self as b, Cx, Exception};
use crate::generated as g;
use crate::generated::types::DomStringOrElementCreationOptions;
use crate::state::{WebState, dom, dom_mut, engine, state};

/// The document element of the document `doc`: its element child.
fn document_element(dom: &Document, doc: NodeId) -> Option<NodeId> {
    dom.element_children(doc).next()
}

/// "The html element of a document": the document element if it is an
/// HTML `html` element.
fn html_element(dom: &Document, doc: NodeId) -> Option<NodeId> {
    document_element(dom, doc).filter(|&e| dom.is_html_element(e, &local_name!("html")))
}

/// The first child of the html element that is a `body` or `frameset`
/// element ("the body element").
fn body_element(dom: &Document, doc: NodeId) -> Option<NodeId> {
    let html = html_element(dom, doc)?;
    dom.element_children(html).find(|&c| {
        dom.is_html_element(c, &local_name!("body"))
            || dom.is_html_element(c, &local_name!("frameset"))
    })
}

/// The `body` element of the document (not a `frameset`): the element that
/// the obsolete color members of `Document` use (Chromium 148: a document
/// with a `frameset` has none).
fn plain_body(dom: &Document, doc: NodeId) -> Option<NodeId> {
    let html = html_element(dom, doc)?;
    dom.element_children(html)
        .find(|&c| dom.is_html_element(c, &local_name!("body")))
}

/// The first `head` child of the html element ("the head element").
fn head_element(dom: &Document, doc: NodeId) -> Option<NodeId> {
    let html = html_element(dom, doc)?;
    dom.element_children(html)
        .find(|&c| dom.is_html_element(c, &local_name!("head")))
}

/// True if the document element of `doc` is an SVG `svg` element.
fn svg_root(dom: &Document, doc: NodeId) -> Option<NodeId> {
    document_element(dom, doc).filter(|&e| {
        dom.element(e)
            .is_some_and(|d| d.name.ns == ns!(svg) && d.name.local == local_name!("svg"))
    })
}

/// "The title element": the first HTML `title` element of the document in
/// tree order, or, under an SVG root, its first SVG `title` child.
fn title_element(dom: &Document, doc: NodeId) -> Option<NodeId> {
    if let Some(svg) = svg_root(dom, doc) {
        return dom.element_children(svg).find(|&c| {
            dom.element(c)
                .is_some_and(|d| d.name.ns == ns!(svg) && d.name.local == local_name!("title"))
        });
    }
    dom.descendants(doc)
        .find(|&n| dom.is_html_element(n, &local_name!("title")))
}

/// The child text content of a node: the data of its text children.
fn child_text_content(dom: &Document, node: NodeId) -> String {
    dom.children(node)
        .filter_map(|c| dom.node(c).as_text())
        .collect()
}

/// "Strip and collapse ASCII whitespace".
fn strip_and_collapse(text: &str) -> String {
    text.split(|c: char| c.is_ascii_whitespace())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The document of `this` when it is the main document (only that one has
/// a URL, an encoding and a content type).
fn is_main(this: NodeId) -> bool {
    this == NodeId::DOCUMENT
}

/// The `is` option of `createElement`; a string in the place of the options
/// means nothing (measured in Chromium).
fn is_option(options: DomStringOrElementCreationOptions) -> Option<swb_dom::LocalName> {
    match options {
        DomStringOrElementCreationOptions::ElementCreationOptions(options) => {
            options.is.map(|is| swb_dom::LocalName::from(is.as_str()))
        }
        DomStringOrElementCreationOptions::DomString(_) => None,
    }
}

impl g::document::DocumentImpl for WebState {
    fn design_mode(cx: &mut Cx<'_>, this: NodeId) -> b::Result<String> {
        crate::editing::commands::design_mode(cx, this)
    }

    fn set_design_mode(cx: &mut Cx<'_>, this: NodeId, value: String) -> b::Result<()> {
        crate::editing::commands::set_design_mode(cx, this, &value)
    }

    fn exec_command(
        cx: &mut Cx<'_>,
        this: NodeId,
        name: String,
        _show_ui: bool,
        value: String,
    ) -> b::Result<bool> {
        crate::editing::commands::exec(cx, this, &name, &value)
    }

    fn query_command_enabled(cx: &mut Cx<'_>, this: NodeId, name: String) -> b::Result<bool> {
        crate::editing::commands::enabled(cx, this, &name)
    }

    fn query_command_indeterm(cx: &mut Cx<'_>, this: NodeId, name: String) -> b::Result<bool> {
        crate::editing::commands::command_indeterm(cx, this, &name)
    }

    fn query_command_state(cx: &mut Cx<'_>, this: NodeId, name: String) -> b::Result<bool> {
        crate::editing::commands::command_state(cx, this, &name)
    }

    fn query_command_supported(_cx: &mut Cx<'_>, this: NodeId, name: String) -> b::Result<bool> {
        Ok(crate::editing::commands::supported(this, &name))
    }

    fn query_command_value(cx: &mut Cx<'_>, this: NodeId, name: String) -> b::Result<String> {
        crate::editing::commands::command_value(cx, this, &name)
    }

    fn active_element(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Option<NodeId>> {
        crate::html::focus::active_element(cx, this)
    }

    /// `styleSheets`; the list of a document other than the window's is
    /// empty (departure: swb styles only the window's document).
    fn style_sheets(cx: &mut Cx<'_>, this: NodeId) -> b::Result<swb_js::Gc<swb_js::Object>> {
        crate::cssom_sheets::style_sheets(cx, this)
    }

    fn adopted_style_sheets(cx: &mut Cx<'_>, this: NodeId) -> b::Result<swb_js::Value> {
        crate::adopted::get(cx, this)
    }

    fn set_adopted_style_sheets(
        cx: &mut Cx<'_>,
        this: NodeId,
        value: swb_js::Value,
    ) -> b::Result<()> {
        crate::adopted::set(cx, this, value)
    }

    fn has_focus(cx: &mut Cx<'_>, this: NodeId) -> b::Result<bool> {
        crate::html::focus::has_focus(cx, this)
    }

    fn fullscreen_enabled(cx: &mut Cx<'_>, this: NodeId) -> b::Result<bool> {
        crate::fullscreen::fullscreen_enabled(cx, this)
    }

    fn webkit_fullscreen_enabled(cx: &mut Cx<'_>, this: NodeId) -> b::Result<bool> {
        crate::fullscreen::fullscreen_enabled(cx, this)
    }

    fn webkit_is_full_screen(cx: &mut Cx<'_>, this: NodeId) -> b::Result<bool> {
        crate::fullscreen::is_fullscreen(cx, this)
    }

    fn fullscreen_element(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Option<NodeId>> {
        crate::fullscreen::fullscreen_element(cx, this)
    }

    fn webkit_fullscreen_element(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Option<NodeId>> {
        crate::fullscreen::fullscreen_element(cx, this)
    }

    fn webkit_current_full_screen_element(
        cx: &mut Cx<'_>,
        this: NodeId,
    ) -> b::Result<Option<NodeId>> {
        crate::fullscreen::fullscreen_element(cx, this)
    }

    fn pointer_lock_element(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Option<NodeId>> {
        crate::pointer_lock::pointer_lock_element(cx, this)
    }

    fn exit_pointer_lock(cx: &mut Cx<'_>, _this: NodeId) -> b::Result<()> {
        crate::pointer_lock::exit_pointer_lock(cx)
    }

    fn exit_fullscreen(cx: &mut Cx<'_>, _this: NodeId) -> b::Result<swb_js::Gc<swb_js::Object>> {
        crate::fullscreen::exit_fullscreen(cx)
    }

    fn webkit_exit_fullscreen(cx: &mut Cx<'_>, _this: NodeId) -> b::Result<()> {
        crate::fullscreen::webkit_exit_fullscreen(cx)
    }

    fn webkit_cancel_full_screen(cx: &mut Cx<'_>, _this: NodeId) -> b::Result<()> {
        crate::fullscreen::webkit_exit_fullscreen(cx)
    }

    fn url(cx: &mut Cx<'_>, this: NodeId) -> b::Result<String> {
        if !is_main(this) && !state(cx.rt)?.doc.parsed_documents.contains(&this) {
            return Ok("about:blank".to_owned());
        }
        Ok(engine(cx.rt)?.url())
    }

    fn document_uri(cx: &mut Cx<'_>, this: NodeId) -> b::Result<String> {
        Self::url(cx, this)
    }

    fn compat_mode(cx: &mut Cx<'_>, this: NodeId) -> b::Result<String> {
        let quirks = dom(cx.rt)?.quirks_mode_of(this) == QuirksMode::Quirks;
        Ok(if quirks { "BackCompat" } else { "CSS1Compat" }.to_owned())
    }

    fn character_set(cx: &mut Cx<'_>, this: NodeId) -> b::Result<String> {
        if !is_main(this) {
            return Ok("UTF-8".to_owned());
        }
        Ok(engine(cx.rt)?.character_set().to_owned())
    }

    fn charset(cx: &mut Cx<'_>, this: NodeId) -> b::Result<String> {
        Self::character_set(cx, this)
    }

    fn input_encoding(cx: &mut Cx<'_>, this: NodeId) -> b::Result<String> {
        Self::character_set(cx, this)
    }

    fn content_type(cx: &mut Cx<'_>, this: NodeId) -> b::Result<String> {
        if let Some(kind) = dom(cx.rt)?.xml_document(this) {
            return Ok(kind.content_type.clone());
        }
        if !is_main(this) {
            return Ok("text/html".to_owned());
        }
        Ok(engine(cx.rt)?.content_type().to_owned())
    }

    fn doctype(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Option<NodeId>> {
        let dom = dom(cx.rt)?;
        Ok(dom
            .children(this)
            .find(|&c| matches!(dom.node(c).data, NodeData::Doctype { .. })))
    }

    fn document_element(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Option<NodeId>> {
        Ok(document_element(dom(cx.rt)?, this))
    }

    /// <https://html.spec.whatwg.org/multipage/dom.html#document.title>
    fn title(cx: &mut Cx<'_>, this: NodeId) -> b::Result<String> {
        let dom = dom(cx.rt)?;
        Ok(title_element(dom, this)
            .map(|t| strip_and_collapse(&child_text_content(dom, t)))
            .unwrap_or_default())
    }

    /// The setter of `document.title`: the text of the title element,
    /// which the document creates if it has none (in the head of an HTML
    /// document, as the first child of an SVG root).
    fn set_title(cx: &mut Cx<'_>, this: NodeId, value: String) -> b::Result<()> {
        let dom = dom(cx.rt)?;
        let Some(root) = document_element(dom, this) else {
            return Ok(());
        };
        let svg = svg_root(dom, this).is_some();
        let html = dom.element(root).is_some_and(|e| e.name.ns == ns!(html));
        let element = match title_element(dom, this) {
            Some(title) if svg || html => title,
            Some(_) | None if !svg && !html => return Ok(()),
            _ if svg => {
                let first = dom.node(root).first_child();
                let name = QualName::new(None, ns!(svg), local_name!("title"));
                let title = create_element(cx, this, name)?;
                let result = dom_mut(cx.rt)?.insert_before(root, title, first);
                dom_result(cx.rt, result)?;
                title
            }
            _ => {
                let Some(head) = head_element(dom, this) else {
                    return Ok(());
                };
                let name = QualName::new(None, ns!(html), local_name!("title"));
                let title = create_element(cx, this, name)?;
                let result = dom_mut(cx.rt)?.append_child(head, title);
                dom_result(cx.rt, result)?;
                title
            }
        };
        string_replace_all(cx, element, &value)
    }

    fn body(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Option<NodeId>> {
        Ok(body_element(dom(cx.rt)?, this))
    }

    /// <https://html.spec.whatwg.org/multipage/dom.html#dom-document-body>,
    /// with Chromium's messages (`tools/probes/web-dom-tree.json`).
    fn set_body(cx: &mut Cx<'_>, this: NodeId, value: Option<b::NodeRef>) -> b::Result<()> {
        let Some(new) = value else {
            return Err(Exception::dom(
                "HierarchyRequestError",
                "The 1st argument provided is either null, or an invalid HTMLElement object.",
            ));
        };
        crate::state::ensure_lent(cx.rt, new.document)?;
        let arena = crate::state::dom_of(cx.rt, new.document)?;
        if !(arena.is_html_element(new.node, &local_name!("body"))
            || arena.is_html_element(new.node, &local_name!("frameset")))
        {
            return Err(Exception::dom(
                "HierarchyRequestError",
                format!(
                    "The new body element is of type '{}'. It must be either a 'BODY' or 'FRAMESET' element.",
                    super::tag_name(arena, new.node)
                ),
            ));
        }
        let value = super::adopt::brought_for_setter(cx.rt, new, this)?;
        let dom = dom(cx.rt)?;
        let old = body_element(dom, this);
        if old == Some(value) {
            return Ok(());
        }
        let (parent, result) = match (old, document_element(dom, this)) {
            (Some(old), _) => match dom.parent(old) {
                Some(parent) => (parent, dom_mut(cx.rt)?.replace_child(parent, value, old)),
                None => return Ok(()),
            },
            (None, None) => {
                return Err(Exception::dom(
                    "HierarchyRequestError",
                    "No document element exists.",
                ));
            }
            (None, Some(root)) => (root, dom_mut(cx.rt)?.append_child(root, value)),
        };
        dom_result(cx.rt, result)?;
        Ok(crate::scripts::after_insertion(cx.rt, parent, &[value])?)
    }

    fn head(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Option<NodeId>> {
        Ok(head_element(dom(cx.rt)?, this))
    }

    fn ready_state(
        cx: &mut Cx<'_>,
        this: NodeId,
    ) -> b::Result<crate::generated::types::DocumentReadyState> {
        Ok(crate::scripts::ready_state(cx.rt, this)?)
    }

    /// `document.hidden` (Page Visibility §4): the page is hidden, or the
    /// document has no browsing context.
    fn hidden(cx: &mut Cx<'_>, this: NodeId) -> b::Result<bool> {
        Ok(!is_main(this) || state(cx.rt)?.doc.retired || engine(cx.rt)?.page_hidden())
    }

    fn visibility_state(
        cx: &mut Cx<'_>,
        this: NodeId,
    ) -> b::Result<crate::generated::types::VisibilityState> {
        use crate::generated::types::VisibilityState;
        Ok(if Self::hidden(cx, this)? {
            VisibilityState::Hidden
        } else {
            VisibilityState::Visible
        })
    }

    fn current_script(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Option<NodeId>> {
        if !is_main(this) {
            return Ok(None);
        }
        Ok(crate::scripts::scripts(cx.rt)?.current_script)
    }

    /// <https://dom.spec.whatwg.org/#dom-document-createelement>, for an
    /// HTML document: the name in ASCII lowercase, an element of the HTML
    /// namespace; the `is` option gives the element an `is` value (ADR 0035).
    fn create_element(
        cx: &mut Cx<'_>,
        this: NodeId,
        local_name: String,
        options: DomStringOrElementCreationOptions,
    ) -> b::Result<NodeId> {
        let Some(hyphen) = element_local_name_hyphen(&local_name) else {
            return Err(Exception::dom(
                "InvalidCharacterError",
                format!("The tag name provided ('{local_name}') is not a valid name."),
            ));
        };
        if let Some(kind) = dom(cx.rt)?.xml_document(this) {
            // "If this is an HTML document or this's content type is
            // application/xhtml+xml, then the HTML namespace; the name as
            // it is, for an XML document (the lowercase is for HTML
            // documents only)".
            let ns = if kind.content_type == "application/xhtml+xml" {
                ns!(html)
            } else {
                ns!()
            };
            let name = QualName::new(None, ns, swb_dom::LocalName::from(local_name));
            return create_element(cx, this, name);
        }
        // The name in ASCII lowercase; most names are, and need no new string.
        let local = if local_name.bytes().any(|b| b.is_ascii_uppercase()) {
            swb_dom::LocalName::from(local_name.to_ascii_lowercase())
        } else {
            swb_dom::LocalName::from(local_name.as_str())
        };
        let name = QualName::new(None, ns!(html), local);
        let is = is_option(options);
        crate::custom_elements::create::create_element(
            cx.rt,
            this,
            name,
            hyphen,
            is.as_ref(),
            "createElement",
        )
    }

    /// <https://dom.spec.whatwg.org/#dom-document-createelementns>
    fn create_element_ns(
        cx: &mut Cx<'_>,
        this: NodeId,
        namespace: Option<String>,
        qualified_name: String,
        options: DomStringOrElementCreationOptions,
    ) -> b::Result<NodeId> {
        let parts = validate_and_extract(namespace, &qualified_name, false)?;
        let hyphen = parts.local.contains('-');
        let name = QualName::new(
            parts.prefix.map(Into::into),
            swb_dom::Namespace::from(parts.namespace.unwrap_or_default()),
            swb_dom::LocalName::from(parts.local),
        );
        let is = is_option(options);
        crate::custom_elements::create::create_element(
            cx.rt,
            this,
            name,
            hyphen,
            is.as_ref(),
            "createElementNS",
        )
    }

    fn create_document_fragment(cx: &mut Cx<'_>, this: NodeId) -> b::Result<NodeId> {
        let result = dom_mut(cx.rt)?.create_node_in(this, NodeData::DocumentFragment);
        dom_result(cx.rt, result)
    }

    fn create_text_node(cx: &mut Cx<'_>, this: NodeId, data: String) -> b::Result<NodeId> {
        let result = dom_mut(cx.rt)?.create_node_in(this, NodeData::Text(data));
        dom_result(cx.rt, result)
    }

    /// `createCDATASection(data)`: "If this is an HTML document, then throw
    /// a `NotSupportedError`".
    /// <https://dom.spec.whatwg.org/#dom-document-createcdatasection>
    fn create_cdata_section(cx: &mut Cx<'_>, this: NodeId, data: String) -> b::Result<NodeId> {
        super::xml::create_cdata_section(cx, this, data)
    }

    fn create_processing_instruction(
        cx: &mut Cx<'_>,
        this: NodeId,
        target: String,
        data: String,
    ) -> b::Result<NodeId> {
        super::xml::create_processing_instruction(cx, this, target, data)
    }

    fn constructor(cx: &mut Cx<'_>) -> b::Result<swb_js::Gc<swb_js::Object>> {
        super::xml::new_document(cx)
    }

    /// `rootElement` of SVG: the document element if it is an `svg` element.
    fn root_element(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Option<NodeId>> {
        Ok(svg_root(dom(cx.rt)?, this))
    }

    fn xml_encoding(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Option<String>> {
        super::xml::xml_encoding(cx, this)
    }

    fn xml_version(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Option<String>> {
        super::xml::xml_version(cx, this)
    }

    fn create_expression(
        cx: &mut Cx<'_>,
        _this: NodeId,
        expression: String,
        resolver: Option<g::types::XPathNSResolver>,
    ) -> b::Result<swb_js::Gc<swb_js::Object>> {
        crate::xpath::create_expression(cx, &expression, resolver)
    }

    fn create_ns_resolver(
        cx: &mut Cx<'_>,
        _this: NodeId,
        node_resolver: swb_js::Value,
    ) -> b::Result<swb_js::Gc<swb_js::Object>> {
        crate::xpath::create_ns_resolver(cx, node_resolver)
    }

    fn evaluate(
        cx: &mut Cx<'_>,
        _this: NodeId,
        expression: String,
        context_node: swb_js::Value,
        resolver: Option<g::types::XPathNSResolver>,
        type_: u16,
        _result: Option<swb_js::Gc<swb_js::Object>>,
    ) -> b::Result<swb_js::Gc<swb_js::Object>> {
        crate::xpath::evaluate_text(cx, &expression, context_node, resolver, type_)
    }

    fn set_xml_version(cx: &mut Cx<'_>, this: NodeId, value: Option<String>) -> b::Result<()> {
        super::xml::set_xml_version(cx, this, value)
    }

    fn xml_standalone(cx: &mut Cx<'_>, this: NodeId) -> b::Result<bool> {
        super::xml::xml_standalone(cx, this)
    }

    fn set_xml_standalone(cx: &mut Cx<'_>, this: NodeId, value: bool) -> b::Result<()> {
        super::xml::set_xml_standalone(cx, this, value)
    }

    fn create_comment(cx: &mut Cx<'_>, this: NodeId, data: String) -> b::Result<NodeId> {
        let result = dom_mut(cx.rt)?.create_node_in(this, NodeData::Comment(data));
        dom_result(cx.rt, result)
    }

    /// <https://dom.spec.whatwg.org/#dom-document-createrange>
    fn create_range(cx: &mut Cx<'_>, this: NodeId) -> b::Result<swb_js::Gc<swb_js::Object>> {
        crate::range::create_for_document(cx, this)
    }

    /// `document.timeline`: the window's `DocumentTimeline` (also for the
    /// documents that scripts create).
    /// <https://drafts.csswg.org/web-animations-1/#dom-document-timeline>
    fn timeline(cx: &mut Cx<'_>, _this: NodeId) -> b::Result<swb_js::Gc<swb_js::Object>> {
        crate::animations::document_timeline(cx)
    }

    /// <https://drafts.csswg.org/web-animations-1/#dom-document-getanimations>
    fn get_animations(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Vec<swb_js::Gc<swb_js::Object>>> {
        crate::animations::document_animations(cx, this)
    }

    /// The document's `Selection`; null for a document without a browsing
    /// context (measured: `createHTMLDocument`, `DOMParser`).
    /// <https://w3c.github.io/selection-api/#dom-document-getselection>
    fn get_selection(
        cx: &mut Cx<'_>,
        this: NodeId,
    ) -> b::Result<Option<swb_js::Gc<swb_js::Object>>> {
        if !is_main(this) {
            return Ok(None);
        }
        crate::selection::selection_object(cx)
    }

    /// <https://dom.spec.whatwg.org/#dom-document-createnodeiterator>
    fn create_node_iterator(
        cx: &mut Cx<'_>,
        _this: NodeId,
        root: b::NodeRef,
        what_to_show: u32,
        filter: Option<crate::generated::types::NodeFilter>,
    ) -> b::Result<swb_js::Gc<swb_js::Object>> {
        crate::node_iterator::create(cx, root, what_to_show, filter)
    }

    /// <https://dom.spec.whatwg.org/#dom-document-createtreewalker>
    fn create_tree_walker(
        cx: &mut Cx<'_>,
        _this: NodeId,
        root: b::NodeRef,
        what_to_show: u32,
        filter: Option<crate::generated::types::NodeFilter>,
    ) -> b::Result<swb_js::Gc<swb_js::Object>> {
        crate::tree_walker::create(cx, root, what_to_show, filter)
    }

    /// `ariaNotify`: no effect without a screen reader (see `dom.idl`).
    fn aria_notify(
        _cx: &mut Cx<'_>,
        _this: NodeId,
        _message: String,
        _options: crate::generated::types::AriaNotificationOptions,
    ) -> b::Result<()> {
        Ok(())
    }

    /// <https://dom.spec.whatwg.org/#dom-document-importnode>
    fn import_node(
        cx: &mut Cx<'_>,
        this: NodeId,
        node: b::NodeRef,
        subtree: bool,
    ) -> b::Result<NodeId> {
        crate::state::ensure_lent(cx.rt, node.document)?;
        if matches!(
            crate::state::dom_of(cx.rt, node.document)?
                .node(node.node)
                .data,
            NodeData::Document
        ) {
            return Err(Exception::dom(
                "NotSupportedError",
                "The node provided is a document, which may not be imported.",
            ));
        }
        if super::shadow::is_shadow_root(crate::state::dom_of(cx.rt, node.document)?, node.node) {
            return Err(Exception::dom(
                "NotSupportedError",
                "The node provided is a shadow root, which may not be imported.",
            ));
        }
        match node.here(cx.rt) {
            Some(here) => super::clone(cx, here, this, subtree),
            None => super::adopt::import_here(cx.rt, node, this, subtree),
        }
    }

    /// <https://dom.spec.whatwg.org/#dom-document-adoptnode>
    fn adopt_node(
        cx: &mut Cx<'_>,
        this: NodeId,
        node: b::NodeRef,
    ) -> b::Result<swb_js::Gc<swb_js::Object>> {
        crate::state::ensure_lent(cx.rt, node.document)?;
        if matches!(
            crate::state::dom_of(cx.rt, node.document)?
                .node(node.node)
                .data,
            NodeData::Document
        ) {
            return Err(Exception::dom(
                "NotSupportedError",
                "The node provided is of type '#document', which may not be adopted.",
            ));
        }
        if super::shadow::is_shadow_root(crate::state::dom_of(cx.rt, node.document)?, node.node) {
            return Err(Exception::dom(
                "HierarchyRequestError",
                "The node provided is a shadow root, which may not be adopted.",
            ));
        }
        match node.here(cx.rt) {
            Some(here) => {
                let result = dom_mut(cx.rt)?.adopt(here, this);
                dom_result(cx.rt, result)?;
            }
            None => {
                super::adopt::transplant(cx.rt, node, this)?;
            }
        }
        Ok(node.object)
    }

    fn create_attribute(
        cx: &mut Cx<'_>,
        this: NodeId,
        local_name: String,
    ) -> b::Result<swb_js::Gc<swb_js::Object>> {
        attrs::create_attribute(cx, this, &local_name)
    }

    fn create_attribute_ns(
        cx: &mut Cx<'_>,
        this: NodeId,
        namespace: Option<String>,
        qualified_name: String,
    ) -> b::Result<swb_js::Gc<swb_js::Object>> {
        attrs::create_attribute_ns(cx, this, namespace, &qualified_name)
    }

    fn create_event(
        cx: &mut Cx<'_>,
        this: NodeId,
        interface: String,
    ) -> b::Result<swb_js::Gc<swb_js::Object>> {
        crate::events::create_event(cx, this, &interface)
    }

    /// <https://dom.spec.whatwg.org/#dom-nonelementparentnode-getelementbyid>
    fn get_element_by_id(
        cx: &mut Cx<'_>,
        this: NodeId,
        element_id: String,
    ) -> b::Result<Option<NodeId>> {
        if element_id.is_empty() {
            return Ok(None);
        }
        Ok(dom(cx.rt)?.get_element_by_id(this, &element_id))
    }

    /// `document.cookie` (HTML §3.1.5, feature 8b): the page's jar.
    fn cookie(cx: &mut Cx<'_>, this: NodeId) -> b::Result<String> {
        crate::cookie::read(cx, is_main(this))
    }

    fn set_cookie(cx: &mut Cx<'_>, this: NodeId, value: String) -> b::Result<()> {
        crate::cookie::write(cx, is_main(this), &value)
    }

    /// `document.domain` (HTML "relaxing the same-origin restriction",
    /// M9 feature 1): the host of the origin; the setter checks and has no
    /// effect (`domain.rs`).
    fn domain(cx: &mut Cx<'_>, _this: NodeId) -> b::Result<String> {
        crate::domain::get(cx)
    }

    fn set_domain(cx: &mut Cx<'_>, this: NodeId, value: String) -> b::Result<()> {
        crate::domain::set(cx, is_main(this), &value)
    }

    /// `document.open()`, `close()`, `write()` and `writeln()` (HTML
    /// "dynamic markup insertion", M9 feature 2; `document_write.rs`).
    fn open(
        cx: &mut Cx<'_>,
        this: NodeId,
        _unused1: Option<String>,
        _unused2: Option<String>,
    ) -> b::Result<NodeId> {
        crate::document_write::open(cx, this)
    }

    fn close(cx: &mut Cx<'_>, this: NodeId) -> b::Result<()> {
        crate::document_write::close(cx, this)
    }

    fn write(cx: &mut Cx<'_>, this: NodeId, text: Vec<String>) -> b::Result<()> {
        crate::document_write::write(cx, this, &text, false)
    }

    fn writeln(cx: &mut Cx<'_>, this: NodeId, text: Vec<String>) -> b::Result<()> {
        crate::document_write::write(cx, this, &text, true)
    }

    fn referrer(cx: &mut Cx<'_>, this: NodeId) -> b::Result<String> {
        if !is_main(this) {
            return Ok(String::new());
        }
        Ok(engine(cx.rt)?.referrer())
    }

    /// `document.location` (HTML §7.4.1): the window's `Location`; null for
    /// a document without a browsing context.
    fn location(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Option<swb_js::Gc<swb_js::Object>>> {
        if !is_main(this) {
            return Ok(None);
        }
        Ok(Some(crate::location::location_object(cx)?))
    }

    /// The window of the main document, or null.
    fn default_view(
        cx: &mut Cx<'_>,
        this: NodeId,
    ) -> b::Result<Option<swb_js::Gc<swb_js::Object>>> {
        // A document that left its frame has no window (measured).
        if !is_main(this) || state(cx.rt)?.doc.retired {
            return Ok(None);
        }
        Ok(Some(crate::state::window_proxy(cx.rt)?))
    }

    fn implementation(cx: &mut Cx<'_>, this: NodeId) -> b::Result<swb_js::Gc<swb_js::Object>> {
        super::implementation::implementation(cx, this)
    }

    fn fonts(cx: &mut Cx<'_>, _this: NodeId) -> b::Result<swb_js::Gc<swb_js::Object>> {
        crate::font_loading::fonts(cx)
    }

    fn get_elements_by_tag_name(
        cx: &mut Cx<'_>,
        this: NodeId,
        qualified_name: String,
    ) -> b::Result<swb_js::Gc<swb_js::Object>> {
        lists::tag_name(cx, this, &qualified_name)
    }

    fn get_elements_by_tag_name_ns(
        cx: &mut Cx<'_>,
        this: NodeId,
        namespace: Option<String>,
        local_name: String,
    ) -> b::Result<swb_js::Gc<swb_js::Object>> {
        lists::tag_name_ns(cx, this, namespace.as_deref(), &local_name)
    }

    fn get_elements_by_class_name(
        cx: &mut Cx<'_>,
        this: NodeId,
        class_names: String,
    ) -> b::Result<swb_js::Gc<swb_js::Object>> {
        lists::class_names(cx, this, &class_names)
    }

    fn get_elements_by_name(
        cx: &mut Cx<'_>,
        this: NodeId,
        element_name: String,
    ) -> b::Result<swb_js::Gc<swb_js::Object>> {
        lists::name(cx, this, &element_name)
    }

    fn images(cx: &mut Cx<'_>, this: NodeId) -> b::Result<swb_js::Gc<swb_js::Object>> {
        lists::document_collection(cx, this, DocCollection::Images)
    }

    fn embeds(cx: &mut Cx<'_>, this: NodeId) -> b::Result<swb_js::Gc<swb_js::Object>> {
        lists::document_collection(cx, this, DocCollection::Embeds)
    }

    fn plugins(cx: &mut Cx<'_>, this: NodeId) -> b::Result<swb_js::Gc<swb_js::Object>> {
        lists::document_collection(cx, this, DocCollection::Plugins)
    }

    fn links(cx: &mut Cx<'_>, this: NodeId) -> b::Result<swb_js::Gc<swb_js::Object>> {
        lists::document_collection(cx, this, DocCollection::Links)
    }

    fn forms(cx: &mut Cx<'_>, this: NodeId) -> b::Result<swb_js::Gc<swb_js::Object>> {
        lists::document_collection(cx, this, DocCollection::Forms)
    }

    fn scripts(cx: &mut Cx<'_>, this: NodeId) -> b::Result<swb_js::Gc<swb_js::Object>> {
        lists::document_collection(cx, this, DocCollection::Scripts)
    }

    fn anchors(cx: &mut Cx<'_>, this: NodeId) -> b::Result<swb_js::Gc<swb_js::Object>> {
        lists::document_collection(cx, this, DocCollection::Anchors)
    }

    fn applets(cx: &mut Cx<'_>, this: NodeId) -> b::Result<swb_js::Gc<swb_js::Object>> {
        lists::document_collection(cx, this, DocCollection::Applets)
    }

    fn all(cx: &mut Cx<'_>, this: NodeId) -> b::Result<swb_js::Gc<swb_js::Object>> {
        lists::document_collection(cx, this, DocCollection::All)
    }

    parent_node_methods!("Document");

    fn parse_html_unsafe(cx: &mut Cx<'_>, html: String) -> b::Result<NodeId> {
        super::unsafe_html::parse_document(cx, &html)
    }

    fn last_modified(cx: &mut Cx<'_>, _this: NodeId) -> b::Result<String> {
        members::last_modified(cx)
    }

    fn dir(cx: &mut Cx<'_>, this: NodeId) -> b::Result<String> {
        let html = html_element(dom(cx.rt)?, this);
        Ok(members::dir(cx, html))
    }

    fn set_dir(cx: &mut Cx<'_>, this: NodeId, value: String) -> b::Result<()> {
        let html = html_element(dom(cx.rt)?, this);
        members::set_attribute(cx, html, "dir", &value)
    }

    fn fg_color(cx: &mut Cx<'_>, this: NodeId) -> b::Result<String> {
        let body = plain_body(dom(cx.rt)?, this);
        Ok(members::attribute(cx, body, "text"))
    }

    fn set_fg_color(cx: &mut Cx<'_>, this: NodeId, value: String) -> b::Result<()> {
        let body = plain_body(dom(cx.rt)?, this);
        members::set_attribute(cx, body, "text", &value)
    }

    fn link_color(cx: &mut Cx<'_>, this: NodeId) -> b::Result<String> {
        let body = plain_body(dom(cx.rt)?, this);
        Ok(members::attribute(cx, body, "link"))
    }

    fn set_link_color(cx: &mut Cx<'_>, this: NodeId, value: String) -> b::Result<()> {
        let body = plain_body(dom(cx.rt)?, this);
        members::set_attribute(cx, body, "link", &value)
    }

    fn vlink_color(cx: &mut Cx<'_>, this: NodeId) -> b::Result<String> {
        let body = plain_body(dom(cx.rt)?, this);
        Ok(members::attribute(cx, body, "vlink"))
    }

    fn set_vlink_color(cx: &mut Cx<'_>, this: NodeId, value: String) -> b::Result<()> {
        let body = plain_body(dom(cx.rt)?, this);
        members::set_attribute(cx, body, "vlink", &value)
    }

    fn alink_color(cx: &mut Cx<'_>, this: NodeId) -> b::Result<String> {
        let body = plain_body(dom(cx.rt)?, this);
        Ok(members::attribute(cx, body, "alink"))
    }

    fn set_alink_color(cx: &mut Cx<'_>, this: NodeId, value: String) -> b::Result<()> {
        let body = plain_body(dom(cx.rt)?, this);
        members::set_attribute(cx, body, "alink", &value)
    }

    fn bg_color(cx: &mut Cx<'_>, this: NodeId) -> b::Result<String> {
        let body = plain_body(dom(cx.rt)?, this);
        Ok(members::attribute(cx, body, "bgcolor"))
    }

    fn set_bg_color(cx: &mut Cx<'_>, this: NodeId, value: String) -> b::Result<()> {
        let body = plain_body(dom(cx.rt)?, this);
        members::set_attribute(cx, body, "bgcolor", &value)
    }

    fn clear(_cx: &mut Cx<'_>, _this: NodeId) -> b::Result<()> {
        Ok(())
    }

    fn capture_events(_cx: &mut Cx<'_>, _this: NodeId) -> b::Result<()> {
        Ok(())
    }

    fn release_events(_cx: &mut Cx<'_>, _this: NodeId) -> b::Result<()> {
        Ok(())
    }

    fn prerendering(_cx: &mut Cx<'_>, _this: NodeId) -> b::Result<bool> {
        Ok(false)
    }

    fn was_discarded(_cx: &mut Cx<'_>, _this: NodeId) -> b::Result<bool> {
        Ok(false)
    }

    fn caret_range_from_point(
        cx: &mut Cx<'_>,
        this: NodeId,
        x: i32,
        y: i32,
    ) -> b::Result<Option<swb_js::Gc<swb_js::Object>>> {
        crate::caret::range_from_point(cx, this, x, y)
    }

    fn caret_position_from_point(
        cx: &mut Cx<'_>,
        this: NodeId,
        x: f64,
        y: f64,
        options: g::types::CaretPositionFromPointOptions,
    ) -> b::Result<Option<swb_js::Gc<swb_js::Object>>> {
        crate::caret::position_from_point(cx, this, x, y, options)
    }

    fn scrolling_element(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Option<NodeId>> {
        crate::cssom_view::scrolling_element(cx.rt, this)
    }

    fn element_from_point(
        cx: &mut Cx<'_>,
        this: NodeId,
        x: f64,
        y: f64,
    ) -> b::Result<Option<NodeId>> {
        Ok(
            crate::cssom_view::elements_from_point(cx.rt, this, x, y, false)?
                .first()
                .copied(),
        )
    }

    fn elements_from_point(
        cx: &mut Cx<'_>,
        this: NodeId,
        x: f64,
        y: f64,
    ) -> b::Result<Vec<NodeId>> {
        crate::cssom_view::elements_from_point(cx.rt, this, x, y, true)
    }
}

/// A new element of the document `doc`.
fn create_element(cx: &mut Cx<'_>, doc: NodeId, name: QualName) -> b::Result<NodeId> {
    let data = NodeData::Element(ElementData::new(name, Vec::new()));
    let result = dom_mut(cx.rt)?.create_node_in(doc, data);
    dom_result(cx.rt, result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_and_collapses_ascii_whitespace() {
        assert_eq!(strip_and_collapse("  Hello \n  world "), "Hello world");
        assert_eq!(strip_and_collapse("a\u{a0}b"), "a\u{a0}b");
        assert_eq!(strip_and_collapse("\t\r\x0c"), "");
    }
}
