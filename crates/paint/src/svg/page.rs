//! The drawing of an SVG image with swb's own styles, layout and paint
//! (ADR 0217): for an image that usvg cannot draw as a browser does, such as
//! one with text.
//!
//! Such an image is a document of its own ("secure static mode",
//! <https://svgwg.org/svg2-draft/conform.html#secure-static-mode>): no script
//! runs, nothing loads but `data:` URLs, and the page that shows it gives it
//! only its size. Its text uses the system's fonts and the fonts of its own
//! `@font-face` rules, through a font context that the SVG images of a page
//! share ([`swb_text::Glyphs::with_image_fonts`]).
//!
//! A drawing keeps nothing: the document is parsed, styled and laid out again
//! for each size that the image is drawn at ([`super::VectorCache`] keeps the
//! pixels). Its page has that size (measured): its media queries see it, and the
//! CSS background and border of its root element do not stretch with the image.
//!
//! The work of a drawing is part of the estimate of the image ([`super::needs`]).
//! Each part has a limit that the estimate knows: the elements, path segments and
//! pixels that usvg found in the image and the images in it, the characters, the
//! steps of the styles ([`swb_style::compute_styles_within`]), the fonts, and what
//! the page paints. A drawing that passes one is left to usvg, or goes without a
//! font or an image in it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};

use data_url::DataUrl;
use swb_css::{CssRule, MediaEnvironment, MediaQueryList, MediaRule, Stylesheet};
use swb_dom::{Document, NodeId, ns};
use swb_layout::{LayoutInput, NaturalSize, NoFormControls, Point, ReplacedSizes, Size};
use swb_style::{StyleMap, Stylist};
use swb_text::{FontContext, Glyphs};
use tiny_skia::{IntSize, Pixmap};
use url::Url;

use super::cost::CountBudget;
use super::needs::{HIDDEN_IMAGES, layouts, style_steps};
use super::{Budget, MAX_NESTING, SharedBudget, VectorCache, css, decode_nested, paint_work, take};
use crate::display_list::{ImageRef, ImageSizes, NoHighlights, Scrolling, build_display_list};
use crate::image::{DecodedImage, ImageKind, SVG_MIME_TYPE};
use crate::path_cost::BLEND;
use crate::raster::{ImageSource, RasterParams, rasterize};

/// A page that is this much longer or shorter than its pixels, in pixels, is not stretched.
const MAX_ROUNDING: f32 = 0.01;

/// The `@font-face` rules that a drawing looks at.
const MAX_FACE_RULES: usize = 256;

/// The work that drawing the display list may take ([`paint_work::fits`]), in estimates of the
/// image: the two are not made in the same way.
const PAINT_MARGIN: f64 = 2.0;

/// What the images in an image may take to draw apart from its estimate: about 60 ms.
const MIN_NESTED_WORK: f64 = 2.0e8;

/// An SVG image that swb draws.
#[derive(Debug)]
pub(super) struct Page {
    source: Arc<str>,
    /// The number of images that this one is in.
    nesting: u32,
    /// What the image and the images in it use ([`Budget`]), which is what a drawing may use.
    used: Budget,
}

impl Page {
    pub(super) fn new(source: &str, nesting: u32, used: Budget) -> Page {
        Page {
            source: source.into(),
            nesting,
            used,
        }
    }

    /// Draws the image in `size` pixels, as a page of `concrete` CSS px. An image without a
    /// `viewBox` has the size `natural` and is stretched to it. `work` is the estimate of this
    /// drawing. `None` if swb cannot draw it, which usvg could read.
    pub(super) fn draw(
        &self,
        size: IntSize,
        (concrete, natural): ((f32, f32), Option<(f32, f32)>),
        work: f64,
        glyphs: &Glyphs<'_>,
    ) -> Option<Pixmap> {
        let view = View::new(size, concrete)?;
        // In depth, as for resvg: a panic here must not take the page with it.
        let drawn = catch_unwind(AssertUnwindSafe(|| {
            let doc = read(&self.source, &view, natural)?;
            glyphs.with_image_fonts(|fonts| {
                fonts.reset_web_fonts();
                let drawn = self.draw_page(&doc, &view, size, work, fonts);
                fonts.reset_web_fonts();
                drawn
            })
        }));
        let Ok(drawn) = drawn else {
            log::warn!("SVG image: its drawing panicked");
            return None;
        };
        drawn
    }

    fn draw_page(
        &self,
        doc: &Document,
        view: &View,
        size: IntSize,
        work: f64,
        fonts: &mut FontContext,
    ) -> Option<Pixmap> {
        let env = MediaEnvironment {
            viewport_width: view.page.width,
            viewport_height: view.page.height,
            device_pixel_ratio: view.scale,
            ..MediaEnvironment::default()
        };
        let base = Url::parse("about:blank").ok()?;
        let stylist = stylist_of(doc, view.root, &base);
        let most_steps = style_steps(&self.used) as u64;
        let styles = swb_style::compute_styles_within(doc, &stylist, &env, &base, most_steps);
        let Some((styles, _)) = styles else {
            log::warn!("SVG image: its style sheets take too long");
            return None;
        };
        let images = Images::of(doc, &styles, self, work);
        let needs = &self.used.needs;
        let faces = stylist.font_faces(&env).into_iter().take(MAX_FACE_RULES);
        fonts.set_web_fonts(faces.map(swb_layout::web_font_face).collect());
        let mut faces_left = (needs.faces as usize, needs.font_bytes as u64);
        let mut tree = None;
        for _ in 0..layouts(needs) as usize {
            let input = LayoutInput {
                document: doc,
                styles: &styles,
                viewport: view.root,
                // The layout of an image does not depend on the page that shows it.
                scale: 1.0,
                replaced: &images,
                controls: &NoFormControls,
                smil: None,
            };
            tree = Some(swb_layout::layout(&input, fonts));
            if !load_fonts(fonts, &mut faces_left) {
                break;
            }
        }
        let scrolling = Scrolling {
            scale: view.scale,
            fonts: Some(fonts),
            ..Scrolling::NONE
        };
        let list = build_display_list(&tree?, &images, &NoHighlights, &scrolling);
        let pixels = (view.scale, (size.width(), size.height()));
        if !paint_work::fits(&list.items, pixels, PAINT_MARGIN * work, fonts) {
            log::warn!("SVG image: its text and its style sheets paint too much");
            return None;
        }
        let mut target = Pixmap::new(size.width(), size.height())?;
        let params = RasterParams {
            scroll: Point::default(),
            viewport_scroll: Point::default(),
            scale: view.scale,
        };
        rasterize(&list, &mut target, params, fonts, &images);
        Some(target)
    }
}

/// How a page is drawn into pixels.
struct View {
    /// The page in CSS px.
    page: Size,
    /// Device pixels per CSS px.
    scale: f32,
    /// The size in CSS px that gives the root element exactly the pixels.
    root: Size,
}

impl View {
    /// The view that fills `size` pixels with a page of `page` CSS px.
    fn new(size: IntSize, (width, height): (f32, f32)) -> Option<View> {
        if !(width > 0.0 && height > 0.0) {
            return None;
        }
        let pixels = (size.width() as f32, size.height() as f32);
        // The rounding of the pixels changes the scale of the longer side less.
        let scale = if width >= height {
            pixels.0 / width
        } else {
            pixels.1 / height
        };
        let root = Size::new(pixels.0 / scale, pixels.1 / scale);
        let usable = scale > 0.0 && scale.is_finite() && root.width.is_finite();
        (usable && root.height.is_finite()).then_some(View {
            page: Size::new(width, height),
            scale,
            root,
        })
    }

    /// True if content of `size` CSS px differs from the page by more than a rounding.
    fn stretches(&self, (width, height): (f32, f32)) -> bool {
        let off = |root: f32, side: f32| (root - side).abs() * self.scale > MAX_ROUNDING;
        off(self.root.width, width) || off(self.root.height, height)
    }
}

/// The document of `source` for `view` (see [`Page::draw`] for `natural`); `None` if its text
/// is not well-formed for swb.
fn read(source: &str, view: &View, natural: Option<(f32, f32)>) -> Option<Document> {
    let mut doc = Document::new();
    let xml = doc.parse_xml_response(source, SVG_MIME_TYPE).ok()??;
    let root = doc
        .children(xml)
        .find(|&node| doc.element(node).is_some())?;
    doc.append_child(NodeId::DOCUMENT, root).ok()?;
    doc.without_links = true;
    if let Some((width, height)) = natural.filter(|&size| view.stretches(size)) {
        let view_box = format!("0 0 {width} {height}");
        doc.set_attr(root, "viewBox", &view_box).ok()?;
        doc.set_attr(root, "preserveAspectRatio", "none").ok()?;
    }
    Some(doc)
}

/// The style sheets of `doc`, and the size `root` of its root element, which nothing in the
/// image changes (measured: not its attributes, and not `!important` rules).
fn stylist_of(doc: &Document, root: Size, base: &Url) -> Stylist {
    let mut stylist = Stylist::new(doc.quirks_mode);
    for node in doc.descendants(NodeId::DOCUMENT) {
        let Some(e) = doc.element(node).filter(|e| {
            &**e.local_name() == "style" && (e.name.ns == ns!(svg) || e.name.ns == ns!(html))
        }) else {
            continue;
        };
        if !css::is_css(e.attr("type")) {
            continue;
        }
        let texts = doc.children(node).filter_map(|n| doc.node(n).as_text());
        let mut sheet = swb_css::parse_stylesheet(&texts.collect::<String>());
        if let Some(media) = e.attr("media") {
            let rule = MediaRule {
                media: MediaQueryList::parse_str(media),
                rules: sheet.rules,
            };
            sheet = Stylesheet {
                rules: vec![CssRule::Media(rule)],
            };
        }
        stylist.add_author_sheet(&sheet, base);
    }
    let Size { width, height } = root;
    let size = format!(
        ":root {{ width: {width}px !important; height: {height}px !important; \
         min-width: 0 !important; min-height: 0 !important; max-width: none !important; \
         max-height: none !important; box-sizing: content-box !important }}"
    );
    stylist.add_user_agent_sheet(&swb_css::parse_stylesheet(&size));
    stylist
}

/// Loads the faces that the last layout asked for, from `data:` URLs and the installed fonts.
/// `left` has the faces and the bytes that the drawing may still load. True if the text must be
/// laid out again.
fn load_fonts(fonts: &mut FontContext, left: &mut (usize, u64)) -> bool {
    let wanted = fonts.take_web_font_requests();
    for &id in &wanted {
        let sources = (fonts.web_font_sources(id).map(<[String]>::to_vec)).filter(|_| left.0 > 0);
        left.0 = left.0.saturating_sub(1);
        let loaded = sources.into_iter().flatten().any(|source| {
            let result = if let Some(name) = swb_layout::local_font_name(&source) {
                let size = fonts.local_font_size(name);
                size.is_some_and(|size| has_bytes(&mut left.1, size))
                    .then(|| fonts.web_font_local(id, name))
            } else {
                data_of(&source).and_then(|(_, data)| {
                    let font = swb_text::decode_web_font("data:", &data);
                    let size = font.as_ref().map_or(0, |font| font.len() as u64);
                    has_bytes(&mut left.1, size)
                        .then(|| font.and_then(|data| fonts.web_font_loaded(id, "data:", &data)))
                })
            };
            if let Some(Err(e)) = &result {
                log::debug!("SVG image: {e}");
            }
            result.is_some_and(|loaded| loaded.is_ok())
        });
        if !loaded {
            fonts.web_font_failed(id);
        }
    }
    !wanted.is_empty()
}

/// Takes the `size` of a font from the bytes `left`; nothing is left if they do not suffice.
fn has_bytes(left: &mut u64, size: u64) -> bool {
    let rest = left.checked_sub(size);
    *left = rest.unwrap_or(0);
    rest.is_some()
}

/// The type and the bytes of a `data:` URL.
fn data_of(url: &str) -> Option<(String, Vec<u8>)> {
    let data = DataUrl::process(url).ok()?;
    let mime = data.mime_type();
    let mime = format!("{}/{}", mime.type_, mime.subtype);
    let (bytes, _) = data.decode_to_vec().ok()?;
    Some((mime, bytes))
}

/// The images in an SVG image, all from `data:` URLs.
struct Images {
    decoded: Vec<DecodedImage>,
    /// The image of each `image` element, and of each `img` of HTML in a `foreignObject`.
    nodes: HashMap<NodeId, usize>,
    /// The image of each URL in the styles.
    urls: HashMap<Arc<str>, usize>,
    vectors: VectorCache,
    /// See [`ImageSource::path_work`].
    path_work: f64,
}

impl Images {
    /// The images of `doc`, which has `styles` and is the image `page`, for a drawing with the
    /// estimate `work`.
    fn of(doc: &Document, styles: &StyleMap, page: &Page, work: f64) -> Images {
        let mut budget = page.used;
        let hidden = page.used.needs.hidden_images > 0.0;
        if hidden {
            budget.elements += HIDDEN_IMAGES.elements;
            budget.segments += HIDDEN_IMAGES.segments;
            budget.raster_pixels += HIDDEN_IMAGES.raster_pixels;
        }
        let reader = RefCell::new(Reader {
            images: Vec::new(),
            seen: HashMap::new(),
            budget: Arc::new(Mutex::new(budget)),
            nesting: page.nesting + 1,
            counting: CountBudget::default(),
        });
        let nodes = doc.descendants(NodeId::DOCUMENT).filter_map(|node| {
            let e = doc.element(node)?;
            let url = match &**e.local_name() {
                "image" => e.svg_href(),
                "img" if hidden && e.is_html() => e.attr("src"),
                _ => None,
            };
            Some((node, reader.borrow_mut().image(url?.trim())?))
        });
        let nodes = nodes.collect();
        let urls = if hidden {
            styles.image_urls()
        } else {
            Vec::new()
        };
        let urls = urls.into_iter().filter_map(|url| {
            let image = reader.borrow_mut().image(&url)?;
            Some((url, image))
        });
        let urls = urls.collect();
        Images {
            nodes,
            urls,
            decoded: reader.into_inner().images,
            // Their estimates are in that of the page, but for roundings.
            vectors: VectorCache::within(2.0 * work + MIN_NESTED_WORK),
            // The rasterizer charges a pixel of an opaque color as one that is blended; the
            // estimates do not.
            path_work: BLEND * PAINT_MARGIN * work,
        }
    }

    fn get(&self, image: &ImageRef) -> Option<&DecodedImage> {
        let index = match image {
            ImageRef::Node(node) => self.nodes.get(node),
            ImageRef::Url(url) => self.urls.get(url),
        };
        self.decoded.get(*index?)
    }
}

/// Decodes the images of an SVG image, each URL once.
struct Reader {
    images: Vec<DecodedImage>,
    seen: HashMap<Box<str>, Option<usize>>,
    /// What they may use.
    budget: SharedBudget,
    /// The number of images that they are in.
    nesting: u32,
    counting: CountBudget,
}

impl Reader {
    /// The index of the image at `url`.
    fn image(&mut self, url: &str) -> Option<usize> {
        if let Some(index) = self.seen.get(url) {
            return *index;
        }
        let image = self.decode(url);
        let index = image.map(|image| {
            self.images.push(image);
            self.images.len() - 1
        });
        self.seen.insert(url.into(), index);
        index
    }

    fn decode(&mut self, url: &str) -> Option<DecodedImage> {
        let (mime, data) = data_of(url)?;
        if mime == SVG_MIME_TYPE {
            if self.nesting > MAX_NESTING {
                return None;
            }
            let image = decode_nested(&data, &self.counting, self.nesting, &self.budget);
            let image = image.map_err(|e| log::debug!("SVG image: {e}")).ok()?;
            return Some(DecodedImage::new(ImageKind::Vector(Box::new(image))));
        }
        let (width, height) = crate::raster_size(&data)?;
        let pixels = f64::from(width) * f64::from(height);
        if !take(&self.budget, 0.0, 0.0, pixels) {
            log::warn!("SVG image: too many pixels in embedded images");
            return None;
        }
        crate::decode(&data).ok()
    }
}

impl ReplacedSizes for Images {
    fn natural_size(&self, node: NodeId) -> Option<NaturalSize> {
        Some(self.get(&ImageRef::Node(node))?.natural_size())
    }

    fn is_vector(&self, node: NodeId) -> bool {
        self.get(&ImageRef::Node(node))
            .is_some_and(DecodedImage::is_vector)
    }
}

impl ImageSizes for Images {
    fn size(&self, image: &ImageRef) -> Option<NaturalSize> {
        Some(self.get(image)?.natural_size())
    }
}

impl ImageSource for Images {
    fn image(&self, image: &ImageRef) -> Option<&DecodedImage> {
        self.get(image)
    }

    fn vector_cache(&self) -> Option<&VectorCache> {
        Some(&self.vectors)
    }

    fn path_work(&self) -> Option<f64> {
        Some(self.path_work)
    }
}

#[cfg(test)]
mod tests {
    use super::super::decode;
    use super::*;

    fn svg(attributes: &str, content: &str) -> String {
        format!("<svg xmlns='http://www.w3.org/2000/svg' {attributes}>{content}</svg>")
    }

    /// The image in `size` pixels, as the page of `page` CSS px.
    fn drawn(source: &str, size: (u32, u32), page: (f32, f32)) -> Pixmap {
        let image = decode(source.as_bytes()).unwrap();
        assert!(image.page.is_some(), "usvg draws {source}");
        let size = IntSize::from_wh(size.0, size.1).unwrap();
        let mut fonts = FontContext::for_tests();
        image.render(size, page, &fonts.glyphs()).unwrap()
    }

    /// The box (left, top, right, bottom) of the pixels of `color`.
    fn bounds(pixmap: &Pixmap, color: [u8; 4]) -> Option<[u32; 4]> {
        let width = pixmap.width();
        let found = (pixmap.pixels().iter().enumerate())
            .filter(|(_, p)| [p.red(), p.green(), p.blue(), p.alpha()] == color)
            .map(|(i, _)| (i as u32 % width, i as u32 / width));
        found.fold(None, |area: Option<[u32; 4]>, (x, y)| {
            let [l, t, r, b] = area.unwrap_or([x, y, x + 1, y + 1]);
            Some([l.min(x), t.min(y), r.max(x + 1), b.max(y + 1)])
        })
    }

    const BLACK: [u8; 4] = [0, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const RED: [u8; 4] = [255, 0, 0, 255];

    /// A glyph with straight sides: the stem of "l" in Liberation Sans, from 137 to 317 of
    /// 2048 units, 1484 units high.
    const STEM: &str = "<text y='90' font-family='Liberation Sans' font-size='100'>l</text>";

    #[test]
    fn text_is_drawn_with_the_fonts_of_the_system() {
        let p = drawn(
            &svg("width='50' height='100'", STEM),
            (100, 200),
            (50.0, 100.0),
        );
        let [left, top, right, bottom] = bounds(&p, BLACK).unwrap();
        let near = |pixel: u32, edge: f32| (pixel as f32 - edge).abs() <= 1.5;
        assert!(near(left, 13.4) && near(right, 31.0), "{left} to {right}");
        assert!(near(top, 35.1) && near(bottom, 180.0), "{top} to {bottom}");
    }

    /// A usual chart with labels keeps all its shapes: what the rasterizer charges for the
    /// edges and the pixels of a path is less than what the image may take.
    #[test]
    fn text_takes_no_shapes_away() {
        use std::fmt::Write as _;
        let text = "<text x='4' y='12' font-family='Liberation Sans' font-size='9'>l</text>";
        let attributes = "width='400' height='400' viewBox='0 0 400 400'";
        let (mut lines, mut areas, mut rings) = (String::new(), String::new(), String::new());
        for i in 0..120 {
            let y = 20 + 3 * i;
            write!(lines, "<path d='M0 {y}L400 {}' stroke='red'/>", y + 7).unwrap();
            write!(
                areas,
                "<rect y='{y}' width='400' height='380' fill='#0{}f'/>",
                i % 10
            )
            .unwrap();
            let r = 20 + i;
            write!(
                rings,
                "<circle cx='200' cy='210' r='{r}' fill='none' stroke='#00f'/>"
            )
            .unwrap();
        }
        for shapes in [lines, areas, rings] {
            let render = |content: &str| {
                let source = svg(attributes, content);
                let image = decode(source.as_bytes()).unwrap();
                let size = IntSize::from_wh(800, 800).unwrap();
                let mut fonts = FontContext::for_tests();
                let pixmap = image.render(size, (400.0, 400.0), &fonts.glyphs()).unwrap();
                (image.page.is_some(), pixmap)
            };
            let (is_ours, with_text) = render(&format!("{shapes}{text}"));
            let (is_usvg, without) = render(&shapes);
            assert!(is_ours && !is_usvg);
            // Below the text, but for the rounding of edges.
            let below = 800 * 30;
            let differ = (with_text.pixels().iter().zip(without.pixels()).skip(below))
                .filter(|(a, b)| {
                    let channels = |p: &tiny_skia::PremultipliedColorU8| {
                        [p.red(), p.green(), p.blue(), p.alpha()]
                    };
                    (channels(a).iter().zip(channels(b))).any(|(&a, b)| a.abs_diff(b) > 40)
                })
                .count();
            assert!(differ < 800, "{differ} pixels differ in {}", &shapes[..60]);
        }
    }

    /// Glyphs that cover each other, which an estimate by characters does not see: the image
    /// is drawn without them.
    #[test]
    fn overlapping_glyphs_are_too_much() {
        let places = |step: f32| {
            let places: Vec<String> = (0..4000).map(|i| (i as f32 * step).to_string()).collect();
            places.join(" ")
        };
        let text = |step: f32, style: &str| {
            format!(
                "<rect width='9' height='9' fill='red'/><text y='190' x='{}' \
                 font-family='Liberation Sans' style='{style}'>{}</text>",
                places(step),
                "@".repeat(4000)
            )
        };
        let source = |content: &str| svg("width='200' height='200' viewBox='0 0 200 200'", content);
        let draws = |content: &str| {
            let p = drawn(&source(content), (400, 400), (200.0, 200.0));
            assert_eq!(bounds(&p, RED).map(|[l, t, ..]| [l, t]), Some([0, 0]));
            bounds(&p, BLACK).is_some()
        };
        assert!(draws(&text(0.05, "font-size:9px")));
        assert!(!draws(&text(0.001, "font-size:200px")));
        assert!(!draws(&text(
            0.001,
            "font-size:150px;stroke:#000;stroke-width:60"
        )));
        assert!(!draws(&text(
            0.001,
            "font-size:120px;text-shadow:0 0 #000,1px 1px #000"
        )));
    }

    /// Each letter on a ring has a mask of its own: a seal in small letters keeps its text, also
    /// with one pixel for a px.
    #[test]
    fn small_letters_on_a_ring_are_drawn() {
        let letters = "THE QUICK BROWN FOX JUMPS OVER A LAZY DOG ".repeat(3);
        let source = svg(
            "width='120' height='120'",
            &format!(
                "<path id='ring' d='M60 113A53 53 0 1 1 60.1 113' fill='none'/>\
                 <text font-family='Liberation Sans' font-size='5'>\
                 <textPath href='#ring'>{letters}</textPath></text>"
            ),
        );
        for pixels in [120, 240] {
            let p = drawn(&source, (pixels, pixels), (120.0, 120.0));
            let inked = p.pixels().iter().filter(|p| p.alpha() > 0).count();
            assert!(inked > 1000, "{inked} pixels at {pixels}");
        }
    }

    /// Turned glyphs have a mask for each quarter of a pixel, and the rasterizer makes them
    /// again when they are too many: many places in a small image are too much, and the same
    /// places with one glyph are not.
    #[test]
    fn the_masks_of_many_places_are_too_much() {
        use std::fmt::Write as _;
        let draws = |glyph: &dyn Fn(u32) -> char| {
            let (mut x, mut y, mut text) = (String::new(), String::new(), String::new());
            for i in 0..4000 {
                write!(x, "{} ", (i % 31) as f32 * 0.13).unwrap();
                write!(y, "{} ", 19.0 + (i / 31 % 29) as f32 * 0.13).unwrap();
                write!(text, "&#{};", u32::from(glyph(i))).unwrap();
            }
            let content = format!(
                "<text transform='rotate(2)' font-family='Liberation Sans' font-size='200' \
                 x='{x}' y='{y}'>{text}</text>"
            );
            let p = drawn(
                &svg("width='20' height='20'", &content),
                (20, 20),
                (20.0, 20.0),
            );
            p.pixels().iter().any(|p| p.alpha() > 0)
        };
        assert!(draws(&|_| 'M'));
        assert!(!draws(&|i| char::from(b'0' + (i % 75) as u8)));
    }

    /// Without a `viewBox` the image stretches with its size, and its text with it.
    #[test]
    fn a_stretched_image_stretches_its_text() {
        let p = drawn(
            &svg("width='50' height='100'", STEM),
            (200, 100),
            (200.0, 100.0),
        );
        let [left, top, right, bottom] = bounds(&p, BLACK).unwrap();
        let near = |pixel: u32, edge: f32| (pixel as f32 - edge).abs() <= 1.5;
        assert!(near(left, 26.8) && near(right, 62.0), "{left} to {right}");
        assert!(near(top, 17.5) && near(bottom, 90.0), "{top} to {bottom}");
    }

    /// Chrome 159: the background and the border of the root element, whose border pushes
    /// the content; media queries see the size that the image is drawn at.
    #[test]
    fn the_root_element_is_a_box_of_css() {
        let rect = "<rect width='5' height='5' fill='red'/>";
        let style = "style='background:#00f'";
        let source = svg(&format!("width='40' height='20' {style}"), rect);
        let p = drawn(&source, (40, 20), (40.0, 20.0));
        assert_eq!(bounds(&p, BLUE), Some([0, 0, 40, 20]));
        assert_eq!(bounds(&p, RED), Some([0, 0, 5, 5]));
        // With a `viewBox` too, beside what it shows.
        let p = drawn(
            &svg(&format!("viewBox='0 0 10 10' {style}"), rect),
            (40, 20),
            (40.0, 20.0),
        );
        assert_eq!(bounds(&p, BLUE), Some([0, 0, 40, 20]));
        assert_eq!(bounds(&p, RED), Some([10, 0, 20, 10]));
        let bordered = svg("width='40' height='20' style='border:3px solid #00f'", rect);
        let p = drawn(&bordered, (40, 20), (40.0, 20.0));
        assert_eq!(bounds(&p, RED), Some([3, 3, 8, 8]));

        let sheet = "<style>@media (max-width: 50px) { rect { fill: #00f } }</style>";
        let source = svg("viewBox='0 0 10 10'", &format!("{sheet}{rect}"));
        let small = drawn(&source, (80, 80), (40.0, 40.0));
        assert_eq!(bounds(&small, BLUE), Some([0, 0, 40, 40]));
        let large = drawn(&source, (80, 80), (80.0, 80.0));
        assert_eq!(bounds(&large, RED), Some([0, 0, 40, 40]));
    }

    /// An image in an image is drawn in the same way; the nesting has a limit.
    #[test]
    fn images_in_an_image_have_text_too() {
        let mut source = svg("width='50' height='100'", STEM);
        let stem = bounds(&drawn(&source, (50, 100), (50.0, 100.0)), BLACK).unwrap();
        for depth in 1..=MAX_NESTING + 1 {
            let href = data_url(&source);
            let image = format!("<image width='50' height='100' href='{href}'/>");
            source = svg("width='50' height='100'", &image);
            if depth <= MAX_NESTING {
                let p = drawn(&source, (50, 100), (50.0, 100.0));
                assert_eq!(bounds(&p, BLACK), Some(stem), "{depth}");
            }
        }
        let image = decode(source.as_bytes()).unwrap();
        let mut fonts = FontContext::for_tests();
        let size = IntSize::from_wh(50, 100).unwrap();
        let p = image.render(size, (50.0, 100.0), &fonts.glyphs()).unwrap();
        assert_eq!(bounds(&p, BLACK), None);
    }

    /// The fonts of the page that shows the image are not those of the image, and the other
    /// way round.
    #[test]
    fn fonts_of_the_image_are_its_own() {
        let face = "<style>@font-face { font-family: Own; src: url(data:,none), local('Liberation \
                    Sans') }</style>";
        let text = STEM.replace("Liberation Sans", "Own, monospace");
        let own = drawn(
            &svg("width='50' height='100'", &format!("{face}{text}")),
            (50, 100),
            (50.0, 100.0),
        );
        let plain = drawn(
            &svg("width='50' height='100'", STEM),
            (50, 100),
            (50.0, 100.0),
        );
        assert_eq!(own, plain);
        let missing = drawn(
            &svg("width='50' height='100'", &text),
            (50, 100),
            (50.0, 100.0),
        );
        assert_ne!(missing, plain);
    }

    /// The deepest text of inline SVG fits the stack of a band of the raster. A deeper one is
    /// not drawn, and its image is as before.
    #[test]
    fn a_deep_image_with_text_fits_a_small_stack() {
        let draw = |depth: usize| {
            let (open, close) = ("<g>".repeat(depth), "</g>".repeat(depth));
            let rect = "<rect y='95' width='5' height='5' fill='blue'/>";
            let source = svg(
                "width='50' height='100'",
                &format!("{open}{STEM}{rect}{close}"),
            );
            let thread = std::thread::Builder::new().stack_size(2 * 1024 * 1024);
            let draw = move || {
                let image = decode(source.as_bytes()).unwrap();
                let size = IntSize::from_wh(50, 100).unwrap();
                let mut fonts = FontContext::for_tests();
                let p = image.render(size, (50.0, 100.0), &fonts.glyphs()).unwrap();
                (bounds(&p, BLACK).is_some(), bounds(&p, BLUE).is_some())
            };
            thread.spawn(draw).unwrap().join().unwrap()
        };
        assert_eq!(draw(60), (true, true));
        assert_eq!(draw(250), (false, true));
    }

    fn data_url(source: &str) -> String {
        let mut url = String::from("data:image/svg+xml,");
        for c in source.chars() {
            match c {
                '%' => url.push_str("%25"),
                '#' => url.push_str("%23"),
                '\'' => url.push_str("%27"),
                '"' => url.push_str("%22"),
                '<' => url.push_str("%3C"),
                '>' => url.push_str("%3E"),
                _ => url.push(c),
            }
        }
        url
    }

    /// The images in an image share its budget, also when it is drawn: many together are not
    /// drawn with text although each alone is.
    #[test]
    fn nested_images_share_one_budget() {
        let inner = svg(
            "width='50' height='100'",
            &format!("<text>{}</text>", "a".repeat(900)),
        );
        let images = |count: usize| {
            let image = |i: usize| {
                // (Different images: the same one is decoded once.)
                let href = data_url(&inner.replace("<text>", &format!("<text x='{i}'>")));
                format!("<image width='50' height='100' href='{href}'/>")
            };
            let images: String = (0..count).map(image).collect();
            decode(svg("width='50' height='100'", &images).as_bytes()).unwrap()
        };
        let page_of = |count: usize| images(count).page.map(|page| page.used.needs);
        let needs = page_of(3).unwrap();
        assert_eq!(needs.characters, 2700.0);
        assert!(page_of(200).is_none());
    }

    /// The styles of an image have a limit that its estimate knows: one that passes it keeps
    /// what usvg draws.
    #[test]
    fn slow_style_sheets_do_not_act() {
        let rects = "<rect width='5' height='5' fill='blue'/>".repeat(300);
        let draw_sheet = |style: &str, sheet: &str| {
            let content =
                format!("<style {style}>{sheet}</style>{STEM}<g><g><g>{rects}</g></g></g>");
            let image = decode(svg("width='50' height='100'", &content).as_bytes()).unwrap();
            let mut fonts = FontContext::for_tests();
            let size = IntSize::from_wh(50, 100).unwrap();
            let p = image.render(size, (50.0, 100.0), &fonts.glyphs()).unwrap();
            assert!(bounds(&p, BLUE).is_some());
            bounds(&p, BLACK).is_some()
        };
        let draw = |style: &str, selector: &str, rules: usize| {
            let rules = format!("{selector} {{ stroke: none }}").repeat(rules);
            draw_sheet(style, &rules)
        };
        let html = "xmlns='http://www.w3.org/1999/xhtml' type='text/CSS'";
        for style in ["", html] {
            assert!(draw(style, "svg g rect", 10));
            assert!(!draw(style, "circle ~ rect", 50));
        }
    }

    /// What the style sheets paint and usvg does not read has a limit too.
    #[test]
    fn slow_paint_of_style_sheets_does_not_act() {
        let draw = |count: usize, css: &str| {
            let rects = "<rect width='500' height='500' fill='blue'/>".repeat(count);
            let content = format!("<style>@media all {{ {css} }}</style>{rects}{STEM}");
            let image = decode(svg("width='500' height='500'", &content).as_bytes()).unwrap();
            let mut fonts = FontContext::for_tests();
            let size = IntSize::from_wh(500, 500).unwrap();
            let p = image.render(size, (500.0, 500.0), &fonts.glyphs()).unwrap();
            bounds(&p, BLACK).is_some()
        };
        let layers = vec!["linear-gradient(red, blue)"; 64].join(",");
        let layers = format!("svg {{ background: {layers} }}");
        assert!(draw(1, "rect { filter: blur(1px) }"));
        assert!(draw(1, "svg { background: linear-gradient(red, blue) }"));
        assert!(!draw(40, "rect { filter: blur(50px) }"));
        let small = "width: 1px; height: 1px; filter: blur(1px)";
        assert!(draw(40, &format!("rect {{ {small} }}")));
        assert!(!draw(
            40,
            &format!("rect {{ {small}; transform: scale(500) }}")
        ));
        assert!(!draw(1, &layers));
        assert!(!draw(40, "rect { mix-blend-mode: multiply; opacity: 0.5 }"));
    }

    /// Measured: only sheets of CSS in the namespaces of SVG and HTML act, with the texts
    /// that they hold directly.
    #[test]
    fn style_elements_are_read_as_in_chrome() {
        let fill = |style: &str| {
            let content = format!("{style}{STEM}<rect width='5' height='5' fill='red'/>");
            let source = svg("width='50' height='100'", &content);
            let p = drawn(&source, (50, 100), (50.0, 100.0));
            bounds(&p, BLUE).is_some()
        };
        assert!(fill("<style>rect { fill: #00f }</style>"));
        assert!(fill("<style type='TEXT/css'>rect { fill: #00f }</style>"));
        assert!(fill("<style>rect { <![CDATA[fill:]]> #00f }</style>"));
        assert!(fill(
            "<style media='(min-width: 40px)'>rect { fill: #00f }</style>"
        ));
        assert!(!fill("<style type=' text/css'>rect { fill: #00f }</style>"));
        assert!(!fill(
            "<style xmlns='http://example.com/'>rect { fill: #00f }</style>"
        ));
        assert!(!fill("<style media='print'>rect { fill: #00f }</style>"));
        // The text of an attribute ends nothing in the sheet.
        assert!(!fill(
            "<style media='all{} rect{fill:#00f} @media all'>a { }</style>"
        ));
    }

    /// The fonts of one image have a limit; a text whose font passes it gets another one.
    #[test]
    fn many_font_faces_are_not_loaded() {
        // The top of the text of the last of `faces` faces, which are all `font`.
        let top = |faces: usize, font: &str| {
            let face = |i| {
                format!(
                    "@font-face {{ font-family: f{i}; src: local('{font}') }} \
                     .f{i} {{ font-family: f{i}, 'Liberation Sans' }}"
                )
            };
            let sheet: String = (0..faces).map(face).collect();
            let text = |i| {
                let fill = if i + 1 == faces { "#00f" } else { "red" };
                format!("<text class='f{i}' y='90' font-size='100' fill='{fill}'>l</text>")
            };
            let texts: String = (0..faces).map(text).collect();
            let content = format!("<style>{sheet}</style>{texts}");
            let source = svg("width='50' height='100'", &content);
            let p = drawn(&source, (50, 100), (50.0, 100.0));
            bounds(&p, BLUE).unwrap()
        };
        // A font that is not installed gives the next one of the list.
        let (own, next) = (top(1, "Liberation Mono"), top(1, "no such font"));
        assert_ne!(own, next);
        assert_eq!(top(16, "Liberation Mono"), own);
        assert_eq!(top(17, "Liberation Mono"), next);
    }

    #[test]
    fn bytes_of_fonts_run_out() {
        let mut left = 10;
        assert!(has_bytes(&mut left, 4));
        assert!(has_bytes(&mut left, 6));
        assert!(!has_bytes(&mut left, 1));
        let mut left = 10;
        assert!(!has_bytes(&mut left, 11));
        assert!(!has_bytes(&mut left, 1));
    }

    /// Measured: the page has the size of the image, whatever its root element says. What a
    /// missing `viewBox` stretches is the content, not the boxes of CSS.
    #[test]
    fn the_page_has_the_size_of_the_image() {
        let rect = "<rect width='10' height='10' fill='red'/>";
        let sheet = "<style>:root { width: 7px !important; max-width: 3px !important; \
                     min-height: 90px !important; background: #00f }</style>";
        let source = svg("width='20' height='20'", &format!("{sheet}{rect}"));
        let p = drawn(&source, (40, 20), (40.0, 20.0));
        assert_eq!(bounds(&p, BLUE), Some([0, 0, 40, 20]));
        assert_eq!(bounds(&p, RED), Some([0, 0, 20, 10]));
        let bordered = "width='20' height='20' style='border: 2px solid #00f'";
        let p = drawn(&svg(bordered, rect), (80, 40), (40.0, 20.0));
        // The border is 2 px thick at 2 pixels per px, and the rest stretched by 2 x 1.
        let red = bounds(&p, RED).unwrap();
        assert_eq!((red[0], red[1]), (4, 4));
        assert_eq!((red[2] - red[0], red[3] - red[1]), (40, 20));
    }

    /// An image with more text than a page can lay out in a frame keeps its shapes.
    #[test]
    fn a_very_long_text_is_not_drawn() {
        let image = |length: usize| {
            let text = format!(
                "<text>{}</text><rect width='5' height='5'/>",
                "a".repeat(length)
            );
            decode(svg("width='50' height='100'", &text).as_bytes()).unwrap()
        };
        assert!(image(10_000).page.is_some());
        assert!(image(200_000).page.is_none());
    }
}
