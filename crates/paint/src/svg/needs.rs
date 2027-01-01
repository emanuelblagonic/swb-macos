//! What an SVG image needs a [`super::page::Page`] for, and the work of drawing one.
//!
//! The estimate of an image ([`super::cost`]) knows what usvg draws. This adds what only
//! swb draws: styles, text, fonts, and what the style sheets paint that usvg does not read.
//! Each has a limit in the estimate, which the drawing keeps to ([`style_steps`],
//! [`Needs::font_bytes`], [`layouts`], [`super::paint_work`]), so a count that is too low here
//! makes a worse picture, not a longer drawing.

use std::collections::HashSet;

use super::cost::RASTER_DECODE;
use super::{Budget, css};

/// The layouts of one drawing: each can find more faces of `@font-face` rules
/// that its text needs.
const MAX_LAYOUTS: f64 = 4.0;

/// The faces of `@font-face` rules that one drawing loads, and the bytes of their fonts.
const MAX_FACES: f64 = 16.0;
const MAX_FACE_BYTES: f64 = 32.0 * 1024.0 * 1024.0;

/// The bytes of fonts for each byte of the sheets that have them (base64, then compressed), and
/// for installed fonts.
const FONT_BYTES: f64 = 8.0;
const LOCAL_FONT_BYTES: f64 = 8.0 * 1024.0 * 1024.0;

/// The properties that usvg does not draw on the root element.
const ROOT_BOX: [&str; 6] = [
    "background",
    "border",
    "padding",
    "outline",
    "box-shadow",
    "backdrop-filter",
];

/// What a style sheet has that usvg does not read.
const SHEET_FEATURES: [&str; 8] = [
    "@media",
    "@supports",
    "@layer",
    "@container",
    "@import",
    "var(",
    "calc(",
    "background",
];

const XHTML_NAMESPACE: &str = "http://www.w3.org/1999/xhtml";

/// The most elements and path segments of an image that swb draws, with copies: the limits of
/// inline SVG.
const MAX_ELEMENTS: f64 = 50_000.0;
const MAX_SEGMENTS: f64 = 1_000_000.0;

/// The most attributes of an element: each selector for one looks at all.
const MAX_ATTRIBUTES: usize = 256;

/// The deepest element that inline SVG draws.
const MAX_DEPTH: usize = 64;

/// The work (see [`super::cost`]) of the styles and the layout of a character and of an
/// element, without style sheets: about 5 µs and 10 µs; and of reading a byte of the image:
/// 10 ns.
const CHARACTER_WORK: f64 = 17_000.0;
const ELEMENT_WORK: f64 = 33_000.0;
const BYTE_WORK: f64 = 33.0;

/// The work of making the mask of a character, about 36 µs, and the characters of an image that
/// have one of their own: those of turned text, and ideographs. Longer text is the same few
/// letters again.
const MASK_WORK: f64 = 120_000.0;
const MAX_MASKS: f64 = 2_000.0;

/// The steps that style sheets may take: for each image that has some, for each of its
/// elements, and for each byte of it; and the work of a step, about 20 ns.
const SHEET_STEPS: f64 = 20_000.0;
const ELEMENT_STEPS: f64 = 500.0;
const BYTE_STEPS: f64 = 1.0 / 16.0;
const STEP_WORK: f64 = 66.0;

/// The steps of an element without style sheets, which [`ELEMENT_WORK`] has.
const PLAIN_ELEMENT_STEPS: f64 = 100.0;

/// The work of a font face, and of a byte of a font: 1 ms and 5 ns.
const FACE_WORK: f64 = 3.3e6;
const FONT_BYTE_WORK: f64 = 16.0;

/// What the style sheets may paint that usvg does not see: for each pixel of the image, and for
/// the image, about 1 ms.
const HIDDEN_PAINT: f64 = 64.0;
const HIDDEN_PAINT_WORK: f64 = 3.3e6;

/// What the images that usvg does not see may use: those of CSS properties, and elements that
/// only the rules of swb show. Only the outermost image has them.
pub(super) const HIDDEN_IMAGES: Budget = Budget {
    elements: 2_000.0,
    segments: 50_000.0,
    raster_pixels: 4.0 * 1024.0 * 1024.0,
    needs: Needs::NONE,
};

/// The work of [`HIDDEN_IMAGES`].
const HIDDEN_WORK: f64 = HIDDEN_IMAGES.elements * (ELEMENT_WORK + ELEMENT_STEPS * STEP_WORK)
    + HIDDEN_IMAGES.raster_pixels * RASTER_DECODE;

/// What images have that usvg does not draw, and swb does: counts for an image and the images
/// in it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Needs {
    /// The images that need a page.
    pages: f64,
    /// The images with style sheets or `var()`, whose styles can take long.
    styled: f64,
    /// Their bytes and their elements, without copies.
    bytes: f64,
    nodes: f64,
    /// The elements with more than [`MAX_ATTRIBUTES`].
    crowded: f64,
    /// The characters of their text and of the HTML in them, and of the text that `use`
    /// elements copy.
    pub(super) characters: f64,
    copied: f64,
    /// Their `@font-face` rules, and the bytes of the fonts that these may load.
    pub(super) faces: f64,
    pub(super) font_bytes: f64,
    /// 1 if the outermost image may show images that usvg does not see.
    pub(super) hidden_images: f64,
}

impl Needs {
    /// Nothing.
    pub(super) const NONE: Needs = Needs {
        pages: 0.0,
        styled: 0.0,
        bytes: 0.0,
        nodes: 0.0,
        crowded: 0.0,
        characters: 0.0,
        copied: 0.0,
        faces: 0.0,
        font_bytes: 0.0,
        hidden_images: 0.0,
    };

    /// What the image `xml`, which is in `nesting` images, needs itself.
    pub(super) fn of(xml: &roxmltree::Document<'_>, nesting: u32) -> Needs {
        type Node<'a, 'b> = roxmltree::Node<'a, 'b>;
        let is_svg = |e: &Node<'_, '_>| e.tag_name().namespace() == Some(super::SVG_NAMESPACE);
        let is_text = |e: &Node<'_, '_>| is_svg(e) && e.tag_name().name() == "text";
        let is_html = |e: &Node<'_, '_>| is_svg(e) && e.tag_name().name() == "foreignObject";
        let root_style = xml.root_element().attribute("style");
        let mut needed = root_style.is_some_and(|style| mentions(&lower(style), &ROOT_BOX));
        let (mut styled, mut has_images, mut data) = (false, false, false);
        let mut needs = Needs {
            bytes: xml.input_text().len() as f64,
            ..Needs::NONE
        };
        let uses = xml
            .descendants()
            .filter(|e| is_svg(e) && e.tag_name().name() == "use");
        let used: HashSet<&str> = uses.filter_map(|e| used_id(&e)).collect();
        for e in xml.descendants().filter(Node::is_element) {
            needs.nodes += 1.0;
            needs.crowded += flag(e.attributes().len() > MAX_ATTRIBUTES);
            if let Some(style) = e.attribute("style").map(lower) {
                styled |= style.contains("var(");
                needed |= mentions(&style, &["var(", "calc("]);
                data |= style.contains("data:");
            }
            let name = e.tag_name().name();
            // (Style sheets in the page are those of both languages.)
            if name == "style" && (is_svg(&e) || e.tag_name().namespace() == Some(XHTML_NAMESPACE))
            {
                let sheet = lower(&css::sheet_text(&e).unwrap_or_default());
                styled |= !sheet.is_empty();
                needed |= !sheet.is_empty()
                    && (e.attribute("media").is_some() || mentions(&sheet, &SHEET_FEATURES));
                data |= sheet.contains("data:");
                needs.add_fonts(&sheet);
            } else if name == "image" && is_svg(&e) {
                has_images = true;
            } else if name == "img" && e.tag_name().namespace() == Some(XHTML_NAMESPACE) {
                data = true;
            } else if (is_text(&e) || is_html(&e))
                && e.ancestors().take(MAX_DEPTH + 2).count() <= MAX_DEPTH + 1
            {
                needed = true;
                // (Text in text and in HTML counts once.)
                if e.ancestors().skip(1).any(|a| is_text(&a) || is_html(&a)) {
                    continue;
                }
                let texts = (e.descendants().filter(Node::is_text)).filter_map(|n| n.text());
                let characters = texts.map(|t| t.chars().count() as f64).sum::<f64>();
                needs.characters += characters;
                let mut ids = e.ancestors().filter_map(|a| a.attribute("id"));
                if ids.any(|id| used.contains(id)) {
                    needs.copied += characters;
                }
            }
        }
        needs.pages = flag(needed);
        needs.styled = flag(styled);
        needs.hidden_images = flag(nesting == 0 && (data || (has_images && styled)));
        needs
    }

    /// Counts the `@font-face` rules of a sheet in lower case.
    fn add_fonts(&mut self, sheet: &str) {
        let faces = sheet.matches("@font-face").count() as f64;
        if faces == 0.0 {
            return;
        }
        self.faces = (self.faces + faces).min(MAX_FACES);
        self.font_bytes += FONT_BYTES * sheet.len() as f64;
        if sheet.contains("local(") {
            self.font_bytes += LOCAL_FONT_BYTES;
        }
        self.font_bytes = self.font_bytes.min(MAX_FACE_BYTES);
    }

    /// Adds the needs of another image.
    pub(super) fn add(&mut self, other: &Needs) {
        *self = self.combined(other, |a, b| a + b);
    }

    /// These without `before`, which they began with.
    pub(super) fn without(&self, before: &Needs) -> Needs {
        self.combined(before, |a, b| a - b)
    }

    fn combined(&self, other: &Needs, f: impl Fn(f64, f64) -> f64) -> Needs {
        Needs {
            pages: f(self.pages, other.pages),
            styled: f(self.styled, other.styled),
            bytes: f(self.bytes, other.bytes),
            nodes: f(self.nodes, other.nodes),
            crowded: f(self.crowded, other.crowded),
            characters: f(self.characters, other.characters),
            copied: f(self.copied, other.copied),
            faces: f(self.faces, other.faces),
            font_bytes: f(self.font_bytes, other.font_bytes),
            hidden_images: f(self.hidden_images, other.hidden_images),
        }
    }
}

fn flag(on: bool) -> f64 {
    f64::from(u8::from(on))
}

fn mentions(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| text.contains(word))
}

fn lower(text: &str) -> String {
    text.to_ascii_lowercase()
}

/// The id of the element that the `use` element `e` copies.
fn used_id<'a>(e: &roxmltree::Node<'a, '_>) -> Option<&'a str> {
    let href =
        (e.attribute("href")).or_else(|| e.attribute(("http://www.w3.org/1999/xlink", "href")));
    href?.trim().strip_prefix('#')
}

/// The work of drawing an image as a page, if it or an image in it needs one: of each
/// drawing, and of each of its pixels. `used` is what they used of their budget. Infinite if
/// swb would not draw all of it.
pub(super) fn work(used: &Budget) -> Option<(f64, f64)> {
    let needs = &used.needs;
    if needs.pages == 0.0 {
        return None;
    }
    let most_characters = swb_layout::svg::MAX_TEXT_CHARS as f64;
    let elements = elements(used);
    if elements > MAX_ELEMENTS
        || used.segments > MAX_SEGMENTS
        || needs.crowded > 0.0
        || needs.characters > most_characters
    {
        return Some((f64::INFINITY, 0.0));
    }
    // (The layout stops at the most characters, with copies.)
    let characters = (needs.characters + needs.copied * used.elements).min(most_characters);
    let steps = if needs.styled > 0.0 {
        style_steps(used)
    } else {
        0.0
    };
    let fixed = needs.bytes * BYTE_WORK
        + characters * CHARACTER_WORK * layouts(needs)
        + characters.min(MAX_MASKS) * MASK_WORK
        + elements * ELEMENT_WORK
        + steps * STEP_WORK
        + needs.faces.min(MAX_FACES) * FACE_WORK
        + needs.font_bytes * FONT_BYTE_WORK
        + needs.hidden_images * HIDDEN_WORK
        + HIDDEN_PAINT_WORK;
    Some((fixed, HIDDEN_PAINT))
}

/// The elements that get styles: usvg counts copies, but not elements that it does not know.
fn elements(used: &Budget) -> f64 {
    used.elements.max(used.needs.nodes)
}

/// The steps that the styles of images that used `used` may take.
pub(super) fn style_steps(used: &Budget) -> f64 {
    let styled = used.needs.styled;
    let each = if styled > 0.0 {
        ELEMENT_STEPS
    } else {
        PLAIN_ELEMENT_STEPS
    };
    (styled + 1.0) * SHEET_STEPS + elements(used) * each + used.needs.bytes * BYTE_STEPS
}

/// The most layouts of a drawing: each finds fonts that the next one needs.
pub(super) fn layouts(needs: &Needs) -> f64 {
    (1.0 + needs.faces).min(MAX_LAYOUTS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn svg(attributes: &str, content: &str) -> String {
        format!("<svg xmlns='http://www.w3.org/2000/svg' {attributes}>{content}</svg>")
    }

    fn of(source: &str) -> Needs {
        Needs::of(&roxmltree::Document::parse(source).unwrap(), 0)
    }

    /// Text in text counts once, and copies count.
    #[test]
    fn the_characters_of_an_image() {
        let count = |content: &str| {
            let source = svg("xmlns:xlink='http://www.w3.org/1999/xlink'", content);
            let needs = of(&source);
            (needs.characters, needs.copied)
        };
        assert_eq!(count("<text>abc</text><title>abc</title>"), (3.0, 0.0));
        assert_eq!(
            count("<text>a<text>b<tspan>c</tspan></text></text>"),
            (3.0, 0.0)
        );
        let used = "<g id='g'><text>abc</text></g><text>de</text>";
        assert_eq!(count(&format!("{used}<use href='#g'/>")), (5.0, 3.0));
        assert_eq!(count(&format!("{used}<use xlink:href=' #g'/>")), (5.0, 3.0));
        assert_eq!(count(&format!("{used}<use href='#h'/>")), (5.0, 0.0));
    }

    #[test]
    fn only_what_usvg_cannot_draw_needs_a_page() {
        let needs = |attributes: &str, content: &str| of(&svg(attributes, content)).pages > 0.0;
        assert!(needs("", "<g><text>a</text></g>"));
        assert!(needs("style='background: red'", ""));
        assert!(needs("", "<style>@media print { }</style>"));
        assert!(needs("", "<rect style='fill: var(--a)'/>"));
        assert!(!needs("", "<title>text</title><rect style='fill: red'/>"));
        assert!(!needs(
            "style='fill: red'",
            "<style>rect { fill: red }</style>"
        ));
        assert!(!needs("", "<text xmlns='http://example.com/'>a</text>"));
    }

    /// What the drawing reads as a style sheet, the estimate counts.
    #[test]
    fn style_sheets_of_an_image() {
        let needs = |element: &str| of(&svg("", element));
        let html = "xmlns='http://www.w3.org/1999/xhtml'";
        for style in ["<style>".into(), format!("<style {html} type='text/CSS'>")] {
            let found = needs(&format!("{style}@Font-Face {{ src: URL(DATA:,) }}</style>"));
            assert_eq!((found.styled, found.faces), (1.0, 1.0), "{style}");
            assert_eq!(found.hidden_images, 1.0, "{style}");
            assert!(found.font_bytes > 0.0, "{style}");
        }
        assert_eq!(
            needs("<style xmlns='http://example.com/'>a{}</style>").styled,
            0.0
        );
        let many = needs(&format!(
            "<style>{}</style>",
            "@font-face{src:local(a)}".repeat(99)
        ));
        assert_eq!(many.faces, MAX_FACES);
        assert!(many.font_bytes >= LOCAL_FONT_BYTES && many.font_bytes <= MAX_FACE_BYTES);
    }
}
