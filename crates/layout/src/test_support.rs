//! Helpers for unit tests: lay out a document with the bundled test fonts
//! in an 800×600 viewport.

use swb_css::MediaEnvironment;
use swb_dom::{Document, NodeId, local_name, parse_html};
use swb_style::{ElementStates, StyleMap, Stylist, compute_styles};
use swb_text::FontContext;

use crate::{
    BoxFragment, Control, ControlKind, FormControls, FragmentRef, FragmentTree, LayoutContext,
    LayoutInput, NaturalSize, Point, Rect, ReplacedSizes, Size, layout_with,
};

/// The result of a test layout.
pub(crate) struct TestLayout {
    pub(crate) doc: Document,
    pub(crate) tree: FragmentTree,
    /// [`LayoutContext::uncached_layouts`] after the layout.
    pub(crate) uncached_layouts: usize,
    /// True if the float work budget ran out
    /// ([`LayoutContext::float_budget_spent`]).
    pub(crate) float_budget_spent: bool,
    /// The work of columns that is left after the layout.
    pub(crate) column_budget: crate::columns::ColumnBudget,
}

impl TestLayout {
    /// The element with `id`.
    pub(crate) fn node(&self, id: &str) -> NodeId {
        self.doc
            .element_by_id(id)
            .unwrap_or_else(|| panic!("no element #{id}"))
    }

    /// The union of the border boxes of the element with `id`.
    pub(crate) fn rect(&self, id: &str) -> Rect {
        let node = self.node(id);
        self.tree
            .element_boxes()
            .get(&node)
            .copied()
            .unwrap_or_else(|| panic!("#{id} has no box"))
    }

    /// All text fragments with their absolute positions, in tree order.
    pub(crate) fn texts(&self) -> Vec<(Rect, String)> {
        let mut out = Vec::new();
        self.tree.walk(|f, origin| {
            if let FragmentRef::Text(t) = f {
                out.push((t.rect.translate(origin), t.text.to_string()));
            }
        });
        out
    }

    /// The root box fragment.
    pub(crate) fn root(&self) -> &BoxFragment {
        self.tree
            .root
            .as_ref()
            .expect("the document has a root box")
    }
}

/// Lays out an HTML document.
pub(crate) fn layout_html(html: &str) -> TestLayout {
    layout_document(parse_html(html))
}

/// Lays out an HTML document that was created with scripting enabled
/// (JavaScript on).
pub(crate) fn layout_html_scripting(html: &str) -> TestLayout {
    layout_document(swb_dom::parse_html_with(html, true))
}

/// A host of the popover algorithms that fires no events.
pub(crate) struct SilentHost<'a>(pub(crate) &'a mut Document);

impl swb_dom::TopLayerHost for SilentHost<'_> {
    fn doc(&mut self) -> &mut Document {
        self.0
    }

    fn fire_beforetoggle(
        &mut self,
        _: NodeId,
        _: swb_dom::ToggleState,
        _: swb_dom::ToggleState,
        _: bool,
        _: Option<NodeId>,
    ) -> Option<bool> {
        Some(true)
    }

    fn queue_toggle_task(&mut self, element: NodeId, serial: u64) {
        let _ = self.0.take_toggle(element, serial);
    }
}

/// Lays out an HTML document after showing the popovers with the ids
/// `open`, in order.
pub(crate) fn layout_with_popovers(html: &str, open: &[&str]) -> TestLayout {
    let mut doc = parse_html(html);
    for id in open {
        let element = doc
            .element_by_id(id)
            .unwrap_or_else(|| panic!("no element #{id}"));
        swb_dom::show_popover(&mut SilentHost(&mut doc), element, true, None).expect("shows");
    }
    layout_document(doc)
}

/// Lays out a document.
pub(crate) fn layout_document(doc: Document) -> TestLayout {
    layout_document_with(doc, &mut FontContext::for_tests(), 1.0)
}

/// Lays out an HTML document at the page scale `scale` (ADR 0063 section
/// 5): the styles and the layout get the scale, the viewport stays 800 x
/// 600 CSS px.
pub(crate) fn layout_html_at(html: &str, scale: f32) -> TestLayout {
    layout_document_with(parse_html(html), &mut FontContext::for_tests(), scale)
}

/// Lays out a document with the fonts of `fonts` at the page scale `scale`.
pub(crate) fn layout_document_with(
    doc: Document,
    fonts: &mut FontContext,
    scale: f32,
) -> TestLayout {
    let styles = styles_at(&doc, scale);
    let mut memory = crate::LayoutMemory::default();
    let mut ctx = LayoutContext::new(fonts, &mut memory);
    let input = LayoutInput {
        document: &doc,
        styles: &styles,
        viewport: Size::new(800.0, 600.0),
        scale,
        replaced: &TestImages(&doc),
        controls: &TestControls(&doc),
        smil: None,
    };
    let tree = layout_with(&input, &mut ctx);
    TestLayout {
        uncached_layouts: ctx.uncached_layouts,
        float_budget_spent: ctx.float_budget_spent,
        column_budget: ctx.column_budget.clone(),
        doc,
        tree,
    }
}

/// The images of `<img>` elements whose `src` is `40x30` (the natural width and height in px)
/// or `4:3` (only a ratio), for tests.
pub(crate) struct TestImages<'a>(pub(crate) &'a Document);

impl ReplacedSizes for TestImages<'_> {
    fn natural_size(&self, node: NodeId) -> Option<NaturalSize> {
        let src = self.0.element(node)?.attr("src")?;
        let pair = |separator: char| {
            let (a, b) = src.split_once(separator)?;
            Some((a.parse::<f32>().ok()?, b.parse::<f32>().ok()?))
        };
        pair('x')
            .map(|(width, height)| NaturalSize::fixed(width, height))
            .or_else(|| {
                pair(':').map(|(width, height)| NaturalSize {
                    ratio: Some(width / height),
                    ..NaturalSize::default()
                })
            })
    }
}

/// Form controls from the attributes of `input`, `textarea`, `select`
/// and `button` elements (the value is the `value` attribute), for tests.
/// The engine keeps the real state of controls.
pub(crate) struct TestControls<'a>(pub(crate) &'a Document);

impl FormControls for TestControls<'_> {
    fn is_control(&self, node: NodeId) -> bool {
        self.control(node).is_some()
    }

    fn control(&self, node: NodeId) -> Option<Control> {
        let doc = self.0;
        let e = doc.element(node).filter(|e| e.is_html())?;
        let number = |name: &str, default: u32| {
            e.attr(name)
                .and_then(|v| v.trim().parse::<u32>().ok())
                .filter(|v| *v > 0)
                .unwrap_or(default)
        };
        let value = |default: &str| e.attr("value").unwrap_or(default).to_owned();
        let mut options = Vec::new();
        let ty = e.attr("type").unwrap_or("text").to_ascii_lowercase();
        let (kind, mut text) = match &**e.local_name() {
            "input" => match ty.as_str() {
                "hidden" => return None,
                "checkbox" => (ControlKind::Checkbox, String::new()),
                "radio" => (ControlKind::Radio, String::new()),
                "submit" => (ControlKind::Button, value("Submit")),
                "reset" => (ControlKind::Button, value("Reset")),
                "button" => (ControlKind::Button, value("")),
                "file" => (ControlKind::File, value("No file chosen")),
                _ => (
                    ControlKind::TextField {
                        size: number("size", 20),
                    },
                    value(""),
                ),
            },
            "textarea" => (
                ControlKind::TextArea {
                    cols: number("cols", 20),
                    rows: number("rows", 2),
                },
                doc.text_content(node),
            ),
            "select" => {
                options = doc
                    .descendants(node)
                    .filter(|&n| doc.is_html_element(n, &local_name!("option")))
                    .map(|n| doc.text_content(n))
                    .collect();
                let selected = doc
                    .descendants(node)
                    .find(|&n| doc.element(n).is_some_and(|o| o.has_attr("selected")))
                    .map(|n| doc.text_content(n));
                (
                    ControlKind::Select,
                    selected
                        .or_else(|| options.first().cloned())
                        .unwrap_or_default(),
                )
            }
            "button" => (ControlKind::ButtonElement, String::new()),
            _ => return None,
        };
        let placeholder = matches!(
            kind,
            ControlKind::TextField { .. } | ControlKind::TextArea { .. }
        ) && text.is_empty()
            && e.attr("placeholder").is_some_and(|p| !p.is_empty());
        if placeholder {
            e.attr("placeholder")
                .unwrap_or_default()
                .clone_into(&mut text);
        }
        // The types that take `field-sizing: content`, with the width of
        // the inner buttons of number and search fields.
        let content_fit = match kind {
            ControlKind::TextField { .. } => match ty.as_str() {
                "search" | "number" => Some(15.0),
                "range" | "color" | "date" | "time" | "month" | "week" | "datetime-local" => None,
                _ => Some(0.0),
            },
            ControlKind::TextArea { .. } | ControlKind::Select | ControlKind::File => Some(0.0),
            _ => None,
        };
        Some(Control {
            kind,
            text,
            placeholder,
            content_fit,
            options,
            caret: None,
            focus: None,
            scroll: Point::default(),
            uncut: false,
            checked: e.has_attr("checked"),
            disabled: e.has_attr("disabled"),
            spin: false,
            date: None,
            button: "Choose file".to_owned(),
        })
    }
}

/// Computed styles with the user-agent stylesheet and the document's
/// `<style>` elements.
pub(crate) fn styles_for(doc: &Document) -> StyleMap {
    styles_at(doc, 1.0)
}

/// The user-agent stylesheet and the `<style>` elements of `doc`.
pub(crate) fn stylist_for(doc: &Document) -> Stylist {
    let mut stylist = Stylist::new(doc.quirks_mode);
    let base = url::Url::parse("about:blank").expect("valid URL");
    let root = doc.document_element().expect("the document has a root");
    for node in doc.descendants(root) {
        if doc.is_html_element(node, &local_name!("style")) {
            let css = doc.text_content(node);
            stylist.add_author_sheet(&swb_css::parse_stylesheet(&css), &base);
        }
    }
    stylist
}

/// [`styles_for`] at the device pixel ratio `scale`.
fn styles_at(doc: &Document, scale: f32) -> StyleMap {
    let stylist = stylist_for(doc);
    let base = url::Url::parse("about:blank").expect("valid URL");
    compute_styles(
        doc,
        &stylist,
        &MediaEnvironment {
            scripting: doc.scripting(),
            device_pixel_ratio: scale,
            ..MediaEnvironment::default()
        },
        &ElementStates::default(),
        &base,
    )
}

/// A no-quirks document whose body has no margin and the font
/// `16px/20px sans-serif`, with `html` as the body's content.
pub(crate) fn body(html: &str) -> String {
    format!("<!DOCTYPE html><body style='margin:0; font: 16px/20px sans-serif'>{html}")
}

/// The rectangles of the text fragments whose text is `text`.
pub(crate) fn rects_of_text(texts: &[(Rect, String)], text: &str) -> Vec<Rect> {
    texts
        .iter()
        .filter(|(_, t)| t == text)
        .map(|(r, _)| *r)
        .collect()
}
