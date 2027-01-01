//! What kind of box an HTML element generates, where more than one stage
//! needs the answer: the replaced elements of swb, the elements whose
//! content generates no boxes, the elements that cannot be list items,
//! and the elements without `::before` and `::after`.
//!
//! The sets follow Chromium 148 (measured with `display: list-item` and
//! with counters in the content of each element), except where a
//! function says otherwise. Layout uses [`is_replaced_element`] for its
//! replaced boxes; the cascade uses [`generates_content_pseudos`]; the
//! counter pass (`counters.rs`) uses the others.

use swb_dom::{ElementData, local_name, ns, parse_integer};

use crate::style_map::PseudoKind;

/// True for the replaced elements that swb lays out as replaced boxes:
/// `img`, image buttons, `video`, `audio`, `iframe` (its content is the frame's document,
/// ADR 0031 section 4), `canvas` (only if `scripting` is true: with
/// scripting disabled, a canvas shows its fallback content) and `svg` in
/// the SVG namespace (an `svg` element that layout reaches is always the
/// outermost one: the content of a replaced box gets no boxes).
/// `scripting` is the scripting flag of the document
/// ([`swb_dom::Document::scripting`]).
pub fn is_replaced_element(element: &ElementData, scripting: bool) -> bool {
    element.is_html()
        && match element.local_name() {
            &local_name!("img")
            | &local_name!("video")
            | &local_name!("audio")
            | &local_name!("iframe") => true,
            &local_name!("canvas") => scripting,
            _ => element.is_image_button(),
        }
        || is_svg_element(element)
}

/// The language that `element` declares for its text: its attribute `lang` in the XML namespace,
/// or else the one without a namespace
/// (<https://html.spec.whatwg.org/multipage/dom.html#the-lang-and-xml:lang-attributes>).
pub(crate) fn language(element: &ElementData) -> Option<&str> {
    let xml = (element.attributes().iter())
        .find(|a| a.name.ns == ns!(xml) && &*a.name.local == "lang")
        .map(|a| a.value.as_str());
    xml.or_else(|| element.attr("lang"))
}

/// True for an `svg` element in the SVG namespace.
pub(crate) fn is_svg_element(element: &ElementData) -> bool {
    element.name.ns == ns!(svg) && *element.local_name() == local_name!("svg")
}

/// False for elements whose element children generate no boxes: the
/// replaced elements, `input`, `textarea`, a drop-down `select` (the
/// options of a list box have boxes), `option` (its text is rendered,
/// its child elements are not), and `progress` and `meter`. swb's layout
/// still renders the content of `progress`, `meter` and `option` outside
/// a `select` (a layout gap); counters in it have no text.
pub(crate) fn renders_children(element: &ElementData, scripting: bool) -> bool {
    if !element.is_html() {
        return true;
    }
    match element.local_name() {
        &local_name!("input")
        | &local_name!("textarea")
        | &local_name!("option")
        | &local_name!("progress")
        | &local_name!("meter") => false,
        &local_name!("select") => is_list_box(element),
        _ => !is_replaced_element(element, scripting),
    }
}

/// True if a `select` element is a list box: its `size` is above 1. As
/// measured in Chromium 148, the `size` attribute is parsed by the HTML
/// rules for non-negative integers into 32 bits; if it is missing,
/// invalid, out of range or 0, the size is 4 with `multiple` and 1
/// without. (So `multiple size=1` is a drop-down, unlike the HTML
/// specification, which makes every `multiple` select a list box.)
fn is_list_box(select: &ElementData) -> bool {
    let size = select
        .attr("size")
        .and_then(parse_integer)
        .and_then(|size| u32::try_from(size).ok())
        .filter(|&size| size != 0)
        .unwrap_or(if select.has_attr("multiple") { 4 } else { 1 });
    size > 1
}

/// True for elements that are not list items with `display: list-item`,
/// as measured in Chromium 148: the replaced elements, form controls
/// (`input`, `select`, `textarea`, `button`), `embed`, `svg`,
/// `fieldset`, `progress`, `meter`, `br` and `wbr`. `object` is a list
/// item, because it shows its fallback content (swb loads no plugins);
/// so is `canvas` with scripting disabled (its fallback content shows).
/// Chromium also gives a number (with an empty marker) to an `img` that
/// failed to load and has `alt` text, and to an `input type=image`; swb
/// does not (style does not know the load state).
pub(crate) fn cannot_be_list_item(element: &ElementData, scripting: bool) -> bool {
    is_replaced_element(element, scripting)
        || element.is_html()
            && matches!(
                element.local_name(),
                &local_name!("input")
                    | &local_name!("select")
                    | &local_name!("textarea")
                    | &local_name!("button")
                    | &local_name!("embed")
                    | &local_name!("fieldset")
                    | &local_name!("progress")
                    | &local_name!("meter")
                    | &local_name!("br")
                    | &local_name!("wbr")
            )
}

/// True for elements whose own counter properties have no effect: `wbr`
/// (as measured in Chromium 148).
pub(crate) fn ignores_counter_properties(element: &ElementData) -> bool {
    element.is_html_named(&local_name!("wbr"))
}

/// True if `::before` and `::after` apply: not for replaced elements, form
/// controls and SVG elements other than `foreignObject`. An `img` has them only while its picture is missing, which
/// layout decides (ADR 0224). (Measured differences from Chromium 148,
/// not changed here: Chromium generates them for `canvas`, `object` and
/// list-box `select` elements, and not for `math`.)
pub(crate) fn generates_content_pseudos(element: &ElementData) -> bool {
    (element.name.ns != ns!(svg) || &**element.local_name() == "foreignObject")
        && !(element.is_html()
            && matches!(
                &**element.local_name(),
                "input"
                    | "select"
                    | "textarea"
                    | "iframe"
                    | "video"
                    | "audio"
                    | "canvas"
                    | "embed"
                    | "object"
                    | "br"
                    | "wbr"
            ))
}

/// True if number, date, time, color and file fields have the boxes and the pseudo-elements
/// of Chromium: on macOS only (ADR 0195). Elsewhere they are plain text fields.
pub const FIELD_PARTS: bool = cfg!(target_os = "macos");

/// The pseudo-elements of the boxes in the field `element`.
pub(crate) fn field_parts(element: &ElementData) -> &'static [PseudoKind] {
    if !FIELD_PARTS || !element.is_html_named(&local_name!("input")) {
        return &[];
    }
    let is = |ty: &&str| {
        element
            .attr("type")
            .is_some_and(|t| t.eq_ignore_ascii_case(ty))
    };
    if is(&"number") {
        &[PseudoKind::SpinButton]
    } else if is(&"file") {
        &[PseudoKind::FileButton]
    } else if is(&"color") {
        &[PseudoKind::SwatchWrapper, PseudoKind::Swatch]
    } else if ["date", "month", "week", "time", "datetime-local"]
        .iter()
        .any(is)
    {
        &[PseudoKind::PickerIndicator]
    } else {
        &[]
    }
}

#[cfg(test)]
mod tests {
    use swb_dom::parse_html;

    use super::*;

    #[test]
    fn element_sets() {
        let doc = parse_html(
            "<img><video></video><audio></audio><input><select></select><textarea></textarea>\
             <progress></progress><meter></meter><button></button><iframe></iframe><embed>\
             <svg></svg><fieldset></fieldset><br><object></object><canvas></canvas><div></div>\
             <select multiple></select><select size=' 4x'></select><select size=1></select>\
             <select multiple size=1></select><select size=4294967296></select>\
             <select multiple size=0></select><option></option><wbr>",
        );
        let body = doc.body().expect("a body");
        let kinds: Vec<(String, bool, bool, bool)> = doc
            .element_children(body)
            .filter_map(|n| doc.element(n))
            .map(|e| {
                (
                    e.local_name().to_string(),
                    is_replaced_element(e, false),
                    renders_children(e, false),
                    cannot_be_list_item(e, false),
                )
            })
            .collect();
        let expected = [
            ("img", true, false, true),
            ("video", true, false, true),
            ("audio", true, false, true),
            ("input", false, false, true),
            ("select", false, false, true),
            ("textarea", false, false, true),
            ("progress", false, false, true),
            ("meter", false, false, true),
            ("button", false, true, true),
            ("iframe", true, false, true),
            ("embed", false, true, true),
            ("svg", true, true, true),
            ("fieldset", false, true, true),
            ("br", false, true, true),
            ("object", false, true, false),
            ("canvas", false, true, false),
            ("div", false, true, false),
            ("select", false, true, true),
            ("select", false, true, true),
            ("select", false, false, true),
            ("select", false, false, true),
            ("select", false, false, true),
            ("select", false, true, true),
            ("option", false, false, false),
            ("wbr", false, true, true),
        ];
        let expected: Vec<(String, bool, bool, bool)> = expected
            .iter()
            .map(|&(n, a, b, c)| (n.to_owned(), a, b, c))
            .collect();
        assert_eq!(kinds, expected);
    }

    #[test]
    fn canvas_is_replaced_with_scripting() {
        let doc = parse_html("<canvas></canvas>");
        let canvas = doc
            .descendants(swb_dom::NodeId::DOCUMENT)
            .find_map(|n| doc.element(n).filter(|e| &**e.local_name() == "canvas"))
            .expect("a canvas");
        assert!(!is_replaced_element(canvas, false));
        assert!(is_replaced_element(canvas, true));
        assert!(renders_children(canvas, false));
        assert!(!renders_children(canvas, true));
        assert!(!cannot_be_list_item(canvas, false));
        assert!(cannot_be_list_item(canvas, true));
    }
}
