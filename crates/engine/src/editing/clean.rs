//! The cleaning of pasted HTML (ADR 0073 section 11).
//!
//! The markup of the clipboard comes from another page and goes into the
//! document of this one, so nothing in it may run, load a document or lie
//! over the page. [`clean`] keeps what is on its lists: elements, attributes,
//! URL schemes and CSS properties. What the lists do not name goes, so an
//! element or an attribute that is new to the browser is not a hole.
//!
//! The lists are words in a string. Names are compared without case: the
//! parser writes some names of SVG with capitals (`attributeName`,
//! `linearGradient`).

use swb_dom::{Document, LocalName, NodeId, QualName, ns};
use swb_style::cssom::StyleDeclarations;

use super::flow::is_block_name;
use crate::image_source::srcset_urls;

/// The HTML elements that stay.
const HTML_ELEMENTS: &str = "\
    a abbr acronym address article aside audio b bdi bdo big blockquote br caption center cite \
    code col colgroup dd del details dfn dir div dl dt em figcaption figure font footer h1 h2 \
    h3 h4 h5 h6 header hgroup hr i img ins kbd li main mark menu nav nobr ol p picture pre q \
    rp rt ruby s samp section small source span strike strong sub summary sup table tbody td \
    tfoot th thead time tr tt u ul var video wbr";

/// The HTML elements that go with their content, because it is not text for
/// the reader. Any other element that is not on the list leaves its content.
const DROPPED_ELEMENTS: &str = "\
    applet area base canvas datalist embed fencedframe frame frameset head iframe link meta \
    noembed noframes noscript object param portal script select style template textarea title \
    track xmp";

/// The attributes of HTML elements that stay, besides `data-*` and `aria-*`.
/// `id` stays on purpose, although it can shadow a named property of `window`:
/// Chromium 148 keeps it (measured). `contenteditable` stays with the values
/// `false` and `plaintext-only` and goes with the others (`true`, empty,
/// `inherit`), as in Chromium (measured): a pasted element is no new host.
const HTML_ATTRIBUTES: &str = "\
    abbr align alt bgcolor border cellpadding cellspacing checked class clear color cols \
    colspan compact contenteditable controls datetime dir disabled face frame headers height \
    hreflang hspace id lang loop media muted noshade nowrap open rel reversed role rowspan \
    rules scope size sizes span start summary target title translate type valign value vspace \
    width";

/// The SVG elements that stay: shapes, text and gradients. Animations can
/// set an attribute to a value that nothing has checked; `use`, `image` and
/// `feImage` load; `style`, `foreignObject`, `title` and `desc` can contain
/// markup that a parser reads as something else.
const SVG_ELEMENTS: &str = "\
    circle clippath defs ellipse g line lineargradient mask path polygon polyline \
    radialgradient rect stop svg text tspan";

const SVG_ATTRIBUTES: &str = "\
    class clip-path clip-rule clippathunits color cx cy d dx dy fill fill-opacity fill-rule \
    font-family font-size font-style font-weight fx fy gradienttransform gradientunits height \
    id mask maskcontentunits maskunits offset opacity points preserveaspectratio r role rx ry \
    spreadmethod stop-color stop-opacity stroke stroke-dasharray stroke-dashoffset \
    stroke-linecap stroke-linejoin stroke-miterlimit stroke-opacity stroke-width text-anchor \
    transform viewbox width x x1 x2 y y1 y2";

/// The `MathML` elements that stay: the presentation elements.
const MATH_ELEMENTS: &str = "\
    math menclose mfrac mi mmultiscripts mn mo mover mpadded mphantom mprescripts mroot mrow \
    ms mspace msqrt mstyle msub msubsup msup mtable mtd mtext mtr munder munderover none \
    semantics";

const MATH_ATTRIBUTES: &str = "\
    accent accentunder class columnalign columnspan depth dir display displaystyle fence \
    height id largeop linethickness lspace mathcolor mathsize mathvariant maxsize minsize \
    movablelimits notation rowalign rowspan rspace scriptlevel separator stretchy symmetric \
    voffset width";

/// The CSS properties of a `style` attribute that stay: those of text, boxes
/// and tables. What puts a box or a text somewhere else is not here
/// (`position`, `inset`, `transform`, negative margins and indents), so a
/// paste stays in its place in the flow of the text; and nothing hides it
/// (`opacity`, `visibility`, `clip-path`).
const PROPERTIES: &str = "\
    background-color border-collapse border-spacing box-sizing caption-side clear color \
    direction display empty-cells float height hyphens letter-spacing line-height \
    list-style-position list-style-type max-height max-width min-height min-width \
    overflow-wrap quotes tab-size table-layout unicode-bidi vertical-align white-space \
    white-space-collapse width word-break word-spacing writing-mode";

/// The first parts of further names of properties that stay. `text-` has
/// `text-shadow`, which can paint outside the pasted element: it stays on
/// purpose, because Chromium 148 keeps it (measured) and the shadow only
/// paints.
const PROPERTY_GROUPS: &str = "\
    border- font- margin- padding- text-";

/// What a URL is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    /// The user follows it.
    Link,
    /// A picture, a sound or a video.
    Media,
}

/// True if `name` is one of the words of `list`.
fn is_on(list: &str, name: &str) -> bool {
    list.split_ascii_whitespace()
        .any(|n| n.eq_ignore_ascii_case(name))
}

/// True if nothing can run through `url`: it is relative, or has one of the
/// known schemes. The URL parser drops tabs and line breaks in a URL and
/// controls before it; here all white space and controls go, so what looks
/// like a scheme to any reader is taken as one.
/// <https://url.spec.whatwg.org/#concept-basic-url-parser>
fn is_safe_url(url: &str, purpose: Use) -> bool {
    let plain: String = url
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .take(64)
        .collect();
    let plain = plain.to_ascii_lowercase();
    let Some((scheme, rest)) = plain.split_once(':') else {
        return true;
    };
    if scheme.contains(['/', '?', '#']) {
        // The colon is in a path, a query or a fragment.
        return true;
    }
    match purpose {
        Use::Link => matches!(scheme, "http" | "https" | "mailto" | "tel" | "sms" | "ftp"),
        Use::Media => match scheme {
            "http" | "https" | "blob" => true,
            "data" => ["image/", "audio/", "video/"]
                .iter()
                .any(|kind| rest.starts_with(kind)),
            _ => false,
        },
    }
}

/// The declarations of a `style` attribute that stay.
fn clean_style(text: &str) -> String {
    let mut block = StyleDeclarations::parse(text, false);
    block.retain(|name, value| {
        let listed = is_on(PROPERTIES, name)
            || PROPERTY_GROUPS
                .split_ascii_whitespace()
                .any(|group| name.starts_with(group) && !name.contains("image"));
        // A function can have a negative result without a sign.
        let moves =
            (name.starts_with("margin-") || name == "text-indent") && value.contains(['-', '(']);
        listed && !moves && !loads(value)
    });
    let text = block.css_text();
    // A shorthand can have a form that its longhands do not show.
    if loads(&text) { String::new() } else { text }
}

/// True if a CSS value can load something, or can hide that it does.
fn loads(value: &str) -> bool {
    let value = value.to_ascii_lowercase();
    ["url(", "src(", "image(", "image-set(", "\\"]
        .iter()
        .any(|part| value.contains(part))
}

/// True if `value` is one reference to an element of the document and
/// nothing else: `url(#a)`.
fn is_local_reference(value: &str) -> bool {
    value
        .trim()
        .strip_prefix("url(#")
        .and_then(|rest| rest.strip_suffix(')'))
        .is_some_and(|id| {
            id.chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
        })
}

/// The value that the attribute `name` of an element gets: `None` if the
/// attribute goes.
fn clean_attribute(element: &str, space: Space, name: &str, value: &str) -> Option<String> {
    let name = name.to_ascii_lowercase();
    let kept = || Some(value.to_owned());
    if name == "style" {
        return Some(clean_style(value)).filter(|text| !text.is_empty());
    }
    match space {
        Space::Html => {
            let safe = match name.as_str() {
                "href" => element == "a" && is_safe_url(value, Use::Link),
                "cite" => is_safe_url(value, Use::Link),
                "src" | "poster" => is_safe_url(value, Use::Media),
                "contenteditable" => matches!(
                    value.to_ascii_lowercase().as_str(),
                    "false" | "plaintext-only"
                ),
                "srcset" => srcset_urls(value).all(|url| is_safe_url(url, Use::Media)),
                _ => {
                    is_on(HTML_ATTRIBUTES, &name)
                        || name.starts_with("data-")
                        || name.starts_with("aria-")
                }
            };
            safe.then(kept).flatten()
        }
        // Another part of the document may be named, nothing else.
        Space::Svg => (is_on(SVG_ATTRIBUTES, &name)
            && (!loads(value) || is_local_reference(value)))
        .then(kept)
        .flatten(),
        Space::Math => is_on(MATH_ATTRIBUTES, &name).then(kept).flatten(),
    }
}

/// The kind of an element, by its namespace.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Space {
    Html,
    Svg,
    Math,
}

/// What happens to an element.
enum Fate {
    Keep(Space),
    /// Its content takes its place.
    Unwrap,
    /// As [`Fate::Unwrap`], but its content stays a paragraph of its own.
    Block,
    Drop,
}

fn fate(name: &QualName, input_type: Option<&str>) -> Fate {
    let local: &str = &name.local;
    if name.ns == ns!(html) {
        // The boxes of a list of tasks; other controls have no use without
        // their form.
        let is_box = |kind: &str| is_on("checkbox radio", kind);
        if is_on(HTML_ELEMENTS, local) || local == "input" && input_type.is_some_and(is_box) {
            Fate::Keep(Space::Html)
        } else if is_on(DROPPED_ELEMENTS, local) {
            Fate::Drop
        } else if is_block_name(local) {
            Fate::Block
        } else {
            Fate::Unwrap
        }
    } else if name.ns == ns!(svg) {
        if is_on(SVG_ELEMENTS, local) {
            Fate::Keep(Space::Svg)
        } else if is_on("a switch", local) {
            Fate::Unwrap
        } else {
            Fate::Drop
        }
    } else if name.ns == ns!(mathml) && is_on(MATH_ELEMENTS, local) {
        Fate::Keep(Space::Math)
    } else {
        Fate::Drop
    }
}

/// Keeps of pasted HTML only what is on the lists of this module.
/// `fragment` is not in a document yet, and no script has seen it.
pub(crate) fn clean(dom: &mut Document, fragment: NodeId) {
    let nodes: Vec<NodeId> = dom.descendants(fragment).skip(1).collect();
    for node in nodes {
        let Some(e) = dom.element(node) else {
            if dom.node(node).as_text().is_none() {
                dom.remove(node);
            }
            continue;
        };
        match fate(&e.name, e.attr("type")) {
            Fate::Keep(space) => clean_attributes(dom, node, space),
            Fate::Drop => dom.remove(node),
            Fate::Unwrap => {
                move_out(dom, node);
                dom.remove(node);
            }
            Fate::Block => {
                let name = QualName::new(None, ns!(html), LocalName::from("div"));
                let block = dom.create_element(name, Vec::new());
                if let (Ok(block), Some(parent)) = (block, dom.parent(node))
                    && dom.insert_before(parent, block, Some(node)).is_ok()
                {
                    move_children(dom, node, block, None);
                }
                dom.remove(node);
            }
        }
    }
}

fn clean_attributes(dom: &mut Document, node: NodeId, space: Space) {
    let Some(e) = dom.element(node) else {
        return;
    };
    let element: &str = e.local_name();
    let changes: Vec<(QualName, Option<String>)> = e
        .attributes()
        .iter()
        .filter_map(|a| {
            // `xlink:href` and the other names with a namespace go.
            let value = (a.name.ns == ns!())
                .then(|| clean_attribute(element, space, &a.name.local, &a.value))
                .flatten();
            (value.as_deref() != Some(&*a.value)).then(|| (a.name.clone(), value))
        })
        .collect();
    for (name, value) in changes {
        let set = value.is_some_and(|v| dom.set_attribute(node, &name, &v).is_ok());
        if !set {
            dom.remove_attribute(node, &name);
        }
    }
    // The parser has taken the `is` attribute already: a definition of the
    // page would make its element of the pasted one, and run its code.
    dom.clear_is_value(node);
}

/// Moves the children of `node` to the place before it.
fn move_out(dom: &mut Document, node: NodeId) {
    if let Some(parent) = dom.parent(node) {
        move_children(dom, node, parent, Some(node));
    }
}

fn move_children(dom: &mut Document, from: NodeId, to: NodeId, next: Option<NodeId>) {
    while let Some(child) = dom.node(from).first_child() {
        dom.remove(child);
        if let Err(error) = dom.insert_before(to, child, next) {
            log::warn!("a part of a paste is lost: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        for url in [
            "javascript:x",
            " \tJava\nScript\r:x",
            "\u{1}javascript:x",
            "java\u{0}script:x",
            "vbscript:x",
            "data:text/html,x",
            "blob:x",
            "view-source:x",
            "\u{a0}javascript\u{2028}:x",
        ] {
            assert!(!is_safe_url(url, Use::Link), "{url:?}");
        }
        for url in [
            "a.html",
            "#a:b",
            "/a:b",
            "?a:b",
            "HTTPS://a.test/",
            "mailto:a",
            "",
            "//a",
        ] {
            assert!(is_safe_url(url, Use::Link), "{url:?}");
        }
        assert!(is_safe_url("data:image/png;base64,AA", Use::Media));
        assert!(!is_safe_url("data:text/html,x", Use::Media));
        assert!(!is_safe_url("javascript:x", Use::Media));
    }

    #[test]
    fn styles() {
        let clean = |text: &str| clean_style(text);
        assert_eq!(
            clean("color: red; position: fixed; inset: 0; font-weight: 700"),
            "color: red; font-weight: 700;"
        );
        assert_eq!(
            clean("background: url(//a.test/x) blue"),
            "background-color: blue;"
        );
        assert_eq!(clean("background-image: u\\72l(//a.test/x)"), "");
        assert_eq!(clean("--x: url(//a.test/x); border-image: url(x) 1"), "");
        assert_eq!(
            clean("list-style: square url(x)"),
            "list-style-position: initial; list-style-type: square;"
        );
        assert_eq!(clean("--a: b; --c: d; opacity: 0; transform: none"), "");
        assert_eq!(
            clean(
                "margin: 0 0 -9px 1px; text-indent: calc(9px * cos(180deg)); margin-top: var(--a)"
            ),
            "margin-right: 0px; margin-left: 1px;"
        );
        // One pass: in seconds before.
        let many: Vec<String> = (0..100_000).map(|i| format!("--p{i}:0;")).collect();
        let start = std::time::Instant::now();
        assert_eq!(clean(&(many.concat() + "color: red")), "color: red;");
        assert!(start.elapsed().as_secs() < 20);
        assert_eq!(
            clean("margin: 1px 2px; content: 'x'; cursor: url(x), auto"),
            "margin: 1px 2px;"
        );
    }

    #[test]
    fn references_and_candidates() {
        let svg = |value: &str| clean_attribute("path", Space::Svg, "mask", value).is_some();
        assert!(svg("url(#a)") && svg(" url(#a-b_1.c) ") && svg("none"));
        for value in [
            "url(#a), url(https://a.test/x)",
            "url(#a) url(//a.test)",
            "url(#a)url(b)",
            "url(//a.test/#a)",
            "url(#a\\)",
            "URL(b)",
        ] {
            assert!(!svg(value), "{value}");
        }
        let srcset = |value: &str| clean_attribute("img", Space::Html, "srcset", value).is_some();
        assert!(srcset("a.png 1x, https://a.test/b,c.png 2x"));
        assert!(srcset("data:image/png;base64,AA 1x, b.png 2x"));
        assert!(!srcset("a.png 1x, javascript:x 2x"));
        assert!(!srcset("data:text/html,x 1x"));
    }

    /// `contenteditable` goes (but `false`), `id` and `text-shadow` stay, as in
    /// Chromium.
    #[test]
    fn kept_as_in_chromium() {
        for value in ["true", "", "inherit"] {
            assert!(clean_attribute("div", Space::Html, "contenteditable", value).is_none());
        }
        for value in ["false", "plaintext-only"] {
            assert!(clean_attribute("div", Space::Html, "contenteditable", value).is_some());
        }
        assert!(clean_attribute("div", Space::Html, "id", "zz").is_some());
        assert_eq!(
            clean_attribute("p", Space::Html, "style", "text-shadow: 9px 9px 0 red").as_deref(),
            Some("text-shadow: 9px 9px 0 red;")
        );
    }

    /// The lists have small letters only, and no name that runs or loads.
    #[test]
    fn lists_are_safe() {
        let lists = [
            HTML_ELEMENTS,
            HTML_ATTRIBUTES,
            SVG_ELEMENTS,
            SVG_ATTRIBUTES,
            MATH_ELEMENTS,
            MATH_ATTRIBUTES,
        ];
        for name in lists.into_iter().flat_map(str::split_ascii_whitespace) {
            assert_eq!(name, name.to_ascii_lowercase());
            assert!(!name.starts_with("on"), "{name}");
        }
        for name in HTML_ELEMENTS.split_ascii_whitespace() {
            assert!(!is_on(DROPPED_ELEMENTS, name), "{name}");
        }
        let risky = "a animate animatemotion animatetransform desc feimage foreignobject image \
                     script set style title use";
        for name in SVG_ELEMENTS.split_ascii_whitespace() {
            assert!(!is_on(risky, name), "{name}");
        }
    }
}
