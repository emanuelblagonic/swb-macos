//! Tests of the layout with a memory (ADR 0190): it is the same as one
//! without, whatever changed since the last one, and does less work.

use std::fmt::Write as _;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use swb_css::MediaEnvironment;
use swb_dom::{Document, NodeId, local_name, parse_html};
use swb_style::{ElementStates, StyleMap, Stylist, compute_styles};
use swb_text::FontContext;

use crate::box_tree::MAX_GENERATED_TEXT;
use crate::test_support::{TestControls, body, stylist_for};
use crate::{
    LayoutContext, LayoutInput, LayoutMemory, MissingImage, NaturalSize, ReplacedSizes, Size,
    layout_with,
};

/// Every image failed to load.
struct NoImages;

impl ReplacedSizes for NoImages {
    fn natural_size(&self, _node: NodeId) -> Option<NaturalSize> {
        None
    }

    fn missing(&self, _node: NodeId) -> Option<MissingImage> {
        Some(MissingImage::Failed)
    }
}

/// A document that is laid out again and again with one memory.
struct Again {
    doc: Document,
    stylist: Stylist,
    styles: StyleMap,
    fonts: FontContext,
    memory: LayoutMemory,
    viewport: Size,
    scale: f32,
}

/// The work of a layout: with the memory, and without
/// ([`LayoutContext::layout_units`]).
#[derive(Clone, Copy, Debug, Default)]
struct Work {
    again: u64,
    full: u64,
}

impl Again {
    /// Lays the document out for the first time.
    fn new(html: &str) -> Self {
        let doc = parse_html(html);
        let mut again = Again {
            stylist: stylist_for(&doc),
            doc,
            styles: StyleMap::default(),
            fonts: FontContext::for_tests(),
            memory: LayoutMemory::default(),
            viewport: Size::new(800.0, 600.0),
            scale: 1.0,
        };
        let work = again.lay_out(html);
        assert_eq!(work.again, work.full, "nothing to keep: {html}");
        again
    }

    /// Lays the document out as it is now and compares the result with a
    /// layout without a memory; `what` names the case.
    fn lay_out(&mut self, what: &str) -> Work {
        let base = url::Url::parse("about:blank").expect("valid URL");
        let environment = MediaEnvironment {
            device_pixel_ratio: self.scale,
            ..MediaEnvironment::default()
        };
        let states = ElementStates::default();
        let mut styles = compute_styles(&self.doc, &self.stylist, &environment, &states, &base);
        styles.keep_equal(&self.styles);
        self.styles = styles;
        let input = LayoutInput {
            document: &self.doc,
            styles: &self.styles,
            viewport: self.viewport,
            scale: self.scale,
            replaced: &NoImages,
            controls: &TestControls(&self.doc),
            smil: None,
        };
        let mut ctx = LayoutContext::new(&mut self.fonts, &mut self.memory);
        let tree = layout_with(&input, &mut ctx);
        let again = ctx.layout_units;
        let mut none = LayoutMemory::default();
        let mut ctx = LayoutContext::new(&mut self.fonts, &mut none);
        let full_tree = layout_with(&input, &mut ctx);
        let full = ctx.layout_units;
        if let Some(difference) = tree.first_difference(&full_tree) {
            panic!("{what}: {difference}");
        }
        let left_over = self.memory.left_over();
        assert!(left_over.is_empty(), "{what}: {left_over:?} stay");
        Work { again, full }
    }

    fn node(&self, id: &str) -> NodeId {
        self.doc
            .element_by_id(id)
            .unwrap_or_else(|| panic!("no element #{id}"))
    }

    fn set_style(&mut self, node: NodeId, style: &str) {
        self.doc.set_attr(node, "style", style).expect("an element");
    }

    /// The elements in the body, and the body.
    fn elements(&self) -> Vec<NodeId> {
        let body = self.doc.body().expect("a body");
        std::iter::once(body)
            .chain(self.doc.descendants(body))
            .filter(|&n| self.doc.element(n).is_some())
            .filter(|&n| !self.doc.is_html_element(n, &local_name!("style")))
            .collect()
    }
}

/// Documents with each kind of box, alone and in the others.
const BODIES: [&str; 25] = [
    "<p>one <b>two</b> three<p>four<br>five <i>six <u>seven</u></i><div><p>eight</div>",
    "<div style='float:left;width:90px'>float</div><p>beside the float</p>\
     <div style='clear:left'>below</div><p>and <span style='float:right'>right</span> more",
    "<div><p style='margin:20px 0'>a</p><div></div><div style='margin:30px 0'></div>\
     <div style='margin-top:-10px'><p style='width:40px;text-align:left'>b</div></div><p style='clear:both'>c",
    "<div style='display:flex;height:120px;gap:5px'><div style='flex:1'><p>one two three</div>\
     <div style='height:50%'><div style='height:100%'>four</div></div>\
     <div style='align-self:center'>five</div></div>",
    "<div style='display:flex;flex-direction:column;width:50%'><p>one</p>\
     <div style='flex:1 0 40px;overflow:auto'><p>two<p>three</div><p style='margin-top:auto'>4</div>",
    "<div style='display:grid;grid-template-columns:auto 1fr 20%;grid-gap:4px'><p>one<p>two two\
     <div style='grid-column:span 2'><p>three</div><p style='align-self:end'>four</div>",
    "<table border style='border-collapse:collapse'><caption>c</caption><tr><td>one<td>two two\
     <tr><td colspan=2 style='border:3px solid'><p>three<p>four</table><p>after",
    "<table style='width:60%'><thead><tr><th>h<th>i<tbody><tr><td style='height:50%'>one\
     <td rowspan=2><div style='height:100%'>two</div><tr><td>three</table>",
    "<div style='columns:3;column-gap:10px'><p>one two three four five six seven eight nine</p>\
     <h2 style='column-span:all'>across</h2><p>ten eleven twelve</p><div><p>thirteen</div></div>",
    "<div style='position:relative;padding:10px'><p>text <b style='position:absolute'>static</b></p>\
     <div style='position:absolute;right:0;bottom:0;width:50%'><p>placed</div>\
     <div><i style='position:fixed;top:5px'>fixed</i></div></div>",
    "<ul><li>one<li style='list-style-position:inside'><p>two<li><ol><li>three</ol><li></ul>",
    "<div style='display:-webkit-box;-webkit-line-clamp:2;-webkit-box-orient:vertical;\
     overflow:hidden;width:60px'><p>one two three four</p><p>five six seven</p></div><p>after",
    "<p>a <span style='display:inline-block;width:50%'><p>in<p>out</span> \
     <span style='vertical-align:top'>top</span> <span style='display:inline-flex'><b>x</b></span>",
    "<style>p::before{content:counter(p) '. ';counter-increment:p}p::after{content:'!'}\
     p::first-letter{font-size:200%}</style><p>one<p>two<div><p>three</div>",
    "<input value=v> <textarea>text</textarea><select><option>a<option>bb</select>\
     <button><b>button</b> text</button><input type=checkbox><p>after",
    "<p>before <svg width=40 height=30><g><rect width=20 height=10 /><path d='M0 0h5v5z'/><text y=20>t</text></g></svg>\
     <svg viewBox='0 0 10 10' style='display:block;width:30%'><circle r=4 /></svg>",
    "<div style='content-visibility:hidden;contain-intrinsic-size:50px'><p>hidden</div>\
     <div style='contain:size;height:40px'><p>contained</div><p>after",
    "<div align=center><table><tr><td>centered</table><p style='width:50%;text-align:left'>half</p>\
     </div><div align=right><div style='width:100px;text-align:start'><p>right</div></div>",
    "<div style='width:200px;text-indent:20px;text-overflow:ellipsis;overflow:hidden'>\
     <p style='text-wrap:balance'>one two three four five six seven</p>\
     <p style='white-space:nowrap'>one two three four five six seven eight nine</p>\
     <pre>  one\n\ttwo</pre></div>",
    "<div style='position:relative;left:10px;transform:scale(2)'><p>moved</div>\
     <div style='position:sticky;top:0'>sticky</div>\
     <div style='aspect-ratio:2;width:30%'><div style='height:50%'><p>ratio</div></div>",
    "<div style='display:contents'><p>one</p>text<span>two<div>three</div>four</span></div>five",
    "<div style='writing-mode:vertical-rl;height:100px'><p>one two three four five</div>\
     <div dir=rtl><p>one two <b>three</b></p><ul><li>four</ul></div>",
    "<div style='float:right;width:50%'><div style='float:left'><p>one</div><p>two</div>\
     <div style='overflow:hidden'><p>beside</div><div style='display:flow-root'><p>too</div>",
    "<fieldset><legend>legend</legend><p>one<div style='display:flex'><p>two</div></fieldset>\
     <details open><summary>s</summary><p>three</details><p>four",
    "<style>img::before{content:'b'}</style><p>one <img src=x alt='a picture'> <img src=x title=t width=90 \
     height=40><p><img src=x style='float:left'><input type=image src=x alt=go> \
     <img src=x style='display:block;width:50%;height:30px'>",
];

/// What the documents are laid out in.
const AROUND: [&str; 6] = [
    "",
    "<div style='columns:2;height:150px'>",
    "<p>above<div style='display:flex'><div style='width:60%'>",
    "<table><tr><td>beside<td>",
    "<div style='float:left;width:300px'>",
    "<div style='position:relative'><p>above</p><div style='position:absolute;top:auto'>",
];

/// The styles that each element of [`BODIES`] gets for a while.
const STYLES: [&str; 15] = [
    "color:red",
    "margin-top:7px",
    "display:none",
    "display:flex",
    "display:inline",
    "float:left",
    "clear:both",
    "position:absolute",
    "width:50%;height:30px",
    "font-size:20px",
    "overflow:hidden",
    "text-align:-webkit-center",
    "column-span:all",
    "columns:1;height:50px",
    "padding:3px;border:2px solid",
];

/// Changes each element of `html` in each way, and back.
fn change_everything(html: &str) -> Work {
    let mut page = Again::new(&body(html));
    let mut total = Work::default();
    let mut check = |page: &mut Again, node: NodeId, change: &str| {
        let work = page.lay_out(&format!("{html}: {node:?} {change}"));
        total.again += work.again;
        total.full += work.full;
    };
    for node in page.elements() {
        let old = page.doc.element(node).and_then(|e| e.attr("style"));
        let old = old.unwrap_or_default().to_owned();
        for style in STYLES {
            page.set_style(node, &format!("{old};{style}"));
            check(&mut page, node, style);
            page.set_style(node, &old);
            check(&mut page, node, "as before");
        }
        let text = page.doc.create_text("new text").expect("room");
        let first = page.doc.node(node).first_child();
        if page.doc.insert_before(node, text, first).is_ok() {
            check(&mut page, node, "with text");
            page.doc.remove(text);
            check(&mut page, node, "without text");
        }
        let parent = page.doc.node(node).parent().expect("in the document");
        let next = page.doc.node(node).next_sibling();
        if page.doc.body() != Some(node) {
            page.doc.remove(node);
            check(&mut page, node, "removed");
            page.doc.insert_before(parent, node, next).expect("back");
            check(&mut page, node, "back");
            // At another place, with another change.
            let body = page.doc.body().expect("a body");
            page.doc.insert_before(body, node, None).expect("moved");
            page.set_style(node, &format!("{old};margin-left:5px"));
            check(&mut page, node, "moved");
            page.doc.insert_before(parent, node, next).expect("back");
            page.set_style(node, &old);
            check(&mut page, node, "moved back");
        }
    }
    total
}

#[test]
fn a_layout_with_a_memory_is_the_one_without() {
    let next = AtomicUsize::new(0);
    let total = Mutex::new(Work::default());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                loop {
                    let case = next.fetch_add(1, Ordering::Relaxed);
                    let Some(html) = BODIES.get(case / AROUND.len()) else {
                        return;
                    };
                    let around = AROUND[case % AROUND.len()];
                    let work = change_everything(&format!("{around}{html}"));
                    let mut total = total.lock().expect("no panic");
                    total.again += work.again;
                    total.full += work.full;
                }
            });
        }
    });
    let total = total.into_inner().expect("no panic");
    // These documents are small: most of their boxes hold the change.
    assert!(4 * total.again < 3 * total.full, "{total:?}");
}

/// A document with many paragraphs, some of them in boxes of their own.
fn long_page() -> String {
    let mut html = String::new();
    for i in 0..200 {
        let _ = write!(html, "<p id=p{i}>paragraph <b>{i}</b></p>");
        if i % 10 == 0 {
            let _ = write!(
                html,
                "<div id=f{i} style='display:flex'><div><p>card</div><div><p>card</div></div>"
            );
        }
    }
    body(&html)
}

#[test]
fn the_work_is_that_of_the_change() {
    let mut page = Again::new(&long_page());
    let same = page.lay_out("nothing changed");
    assert_eq!(same.again, 1, "{same:?}");

    // One paragraph gets higher: the others move, but keep their lines.
    let node = page.node("p50");
    page.set_style(node, "padding:3.3px");
    let one = page.lay_out("one paragraph");
    let full = one.full;
    assert!(full > 500, "{one:?}");
    // The kept boxes count one each.
    assert!(one.again < 250, "{one:?}");

    let node = page.node("f50");
    page.doc.remove(node);
    let gone = page.lay_out("a box removed");
    assert!(gone.again < 250, "{gone:?}");

    // A float: from there on, the lines depend on their places.
    let node = page.node("p100");
    page.set_style(node, "float:left");
    let float = page.lay_out("a float");
    assert!(float.again > 250 && float.again < full, "{float:?}");
    page.set_style(node, "");
    page.lay_out("no float");
}

/// The styles that layout makes for missing images stay the same objects (ADR 0224).
#[test]
fn missing_images_are_kept() {
    let images = "<div><img src=x alt='a picture'><img src=x width=50 height=40></div>".repeat(100);
    let mut again = Again::new(&format!("<p id=p>text</p>{images}<img id=i src=x alt=one>"));
    // The kept boxes count one each.
    let p = again.node("p");
    again.set_style(p, "height:50px");
    let work = again.lay_out("another height");
    assert!(work.again < 120 && work.full > 800, "{work:?}");
    let image = again.node("i");
    again.doc.set_attr(image, "alt", "two").expect("an element");
    let work = again.lay_out("another text");
    assert!(work.again < 120 && work.full > 800, "{work:?}");
}

#[test]
fn a_new_viewport_scale_or_font_keeps_nothing_wrong() {
    let mut page = Again::new(&long_page());
    page.viewport = Size::new(500.0, 600.0);
    let narrow = page.lay_out("a narrow viewport");
    assert_eq!(narrow.again, narrow.full);
    page.scale = 1.5;
    let scaled = page.lay_out("another scale");
    assert_eq!(scaled.again, scaled.full);
    assert_eq!(page.lay_out("the same scale").again, 1);
    page.doc.quirks_mode = swb_dom::QuirksMode::Quirks;
    page.lay_out("quirks");
}

#[test]
fn a_layout_at_a_limit_leaves_no_memory() {
    // More generated text than a layout takes: which part is cut depends on
    // the boxes before it.
    let half = "x ".repeat(MAX_GENERATED_TEXT / 3);
    let html = body(&format!(
        "<style>p::before{{content:'{half}'}}</style><p>a<p id=p>b"
    ));
    let mut page = Again::new(&html);
    assert!(page.memory.is_empty());
    let node = page.node("p");
    page.set_style(node, "display:none");
    let work = page.lay_out("below the limit");
    assert_eq!(work.again, work.full);
    assert!(!page.memory.is_empty());
    assert_eq!(page.lay_out("again").again, 1);
}

#[test]
fn clip_paths_with_clip_paths_are_compared_once() {
    // Each of 30 shapes of a clip path has the next one: 30^8 shapes.
    let mut html = String::from("<svg><rect width=9 height=9 clip-path='url(#c0)'/>");
    for i in 0..8 {
        let _ = write!(html, "<clipPath id=c{i}>");
        let next = i + 1;
        for _ in 0..30 {
            let _ = write!(html, "<rect width=9 height=9 clip-path='url(#c{next})'/>");
        }
        html.push_str("</clipPath>");
    }
    html.push_str("</svg><p id=p>text");
    let mut page = Again::new(&html);
    let p = page.node("p");
    page.set_style(p, "margin:3px");
    let work = page.lay_out("a paragraph below");
    assert!(
        work.again < work.full,
        "the picture is laid out again: {work:?}"
    );
}

#[test]
fn an_item_of_a_container_that_changes_is_laid_out_as_new() {
    // An item is laid out with its own height, with that of its content, and with a
    // given height that is definite or not: none of them is taken for another one.
    let containers = [
        "display:block",
        "display:flex",
        "display:flex;align-items:flex-start",
        "display:flex;align-items:last baseline;height:90px",
        "display:flex;flex-wrap:wrap-reverse;align-items:baseline",
        "display:flex;flex-direction:column",
        "display:flex;flex-direction:column;align-items:flex-start",
        "display:flex;flex-direction:column;height:90px",
        "display:flex;flex-direction:column;min-height:300px;align-items:safe center",
        "display:grid",
        "display:grid;align-items:last baseline;height:90px",
        "display:grid;grid-template-columns:auto auto;align-items:baseline",
    ];
    let sizes = [
        "",
        "height:120px",
        "min-height:120px;flex:1",
        "max-height:12px",
        "height:50%;flex:1 1 auto",
    ];
    let contents = "<p style='height:50%'>two<p>three";
    let items = [
        format!("<table style='SIZE'><tr><td>{contents}</table>"),
        format!("<div style='SIZE'>{contents}</div>"),
        format!("<div style='display:flex;flex-direction:column;SIZE'>{contents}</div>"),
        format!("<div style='display:grid;SIZE'>{contents}</div>"),
        format!("<div style='columns:2;SIZE'>{contents}</div>"),
        "<button style='SIZE'>four<br>five</button>".to_owned(),
        "<textarea style='SIZE'>six</textarea>".to_owned(),
        "<img style='SIZE'>".to_owned(),
    ];
    for size in sizes {
        let items = items.concat().replace("SIZE", size);
        let html = format!("<div id=c style='width:300px'>{items}</div>");
        let mut page = Again::new(&body(&html));
        let c = page.node("c");
        for from in containers {
            for to in containers {
                page.set_style(c, &format!("width:300px;{from}"));
                page.lay_out(&format!("{to} -> {from}, items {size}"));
                page.set_style(c, &format!("width:300px;{to}"));
                page.lay_out(&format!("{from} -> {to}, items {size}"));
            }
        }
    }
}
