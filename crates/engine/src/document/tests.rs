//! Tests of the document state: resource discovery from the journal
//! against the walk of a complete document, invalidation by generation,
//! the parsed-stylesheet cache and the derived data.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use swb_dom::{Document, HtmlParser, NodeId, QualName, local_name, ns};
use swb_layout::Size;
use swb_net::{Fetcher, Loader, NetError, Request, Response, Url};

use super::{DocumentInit, DocumentState, View};
use crate::resources::{Images, SheetSource};

/// A fetcher that fails every request: the tests look at the loads that
/// start, not at their results.
struct NoNetwork;

impl Fetcher for NoNetwork {
    fn fetch(&self, _request: &Request) -> Result<Response, NetError> {
        Err(NetError::UnsupportedScheme("test".to_owned()))
    }
}

fn url() -> Url {
    Url::parse("https://a.test/dir/page.html").unwrap()
}

/// The state of a document: `dom` parsed to the end, or parsed in steps
/// by `parser`.
pub(super) fn state(dom: Document, parser: Option<HtmlParser>, url: &Url) -> DocumentState {
    let loader = Rc::new(Loader::new(Arc::new(NoNetwork), 1, Arc::new(|| {})));
    state_with(dom, parser, url, loader)
}

/// Like [`state`], with a loader of the test's own.
fn state_with(
    dom: Document,
    parser: Option<HtmlParser>,
    url: &Url,
    loader: Rc<Loader>,
) -> DocumentState {
    let mut doc = DocumentState::new(DocumentInit {
        referrer_policy: swb_net::ReferrerPolicy::default(),
        content_type: "text/html".to_owned(),
        dom,
        parser,
        url: url.clone(),
        encoding: encoding_rs::UTF_8,
        images: Images::default(),
        loader,
        clock: swb_web::PageClock::real(),
        storage: swb_web::PageStorage::new(),
        view: View {
            viewport: Size::new(1280.0, 800.0),
            scale: 1.0,
            zoom: 1.0,
            indicators: false,
            color_scheme: swb_css::ColorScheme::Light,
        },
        scroll_target: None,
        parse: Duration::ZERO,
        client: swb_net::NO_CLIENT,
        origin: None,
        site_for_cookies: None,
        frame: false,
        fallback_base: None,
        creator_url: None,
        style_budget: None,
        body_budget: None,
        blobs: super::Blobs::default(),
        font_budget: None,
        fonts: Rc::default(),
        node_room: None,
        animations: super::AnimationSetting::default(),
        media: crate::media::MediaContext::new(),
    });
    doc.run_parser();
    doc
}

/// The state of `html` parsed without pauses (the walk).
pub(super) fn walked(html: &str, url: &Url) -> DocumentState {
    state(swb_dom::parse_html(html), None, url)
}

/// The state of `html` parsed in steps with scripting off (the journal).
fn journaled(html: &str, url: &Url) -> DocumentState {
    let mut dom = Document::new();
    let parser = HtmlParser::new(&mut dom, html, false);
    state(dom, Some(parser), url)
}

/// The loads of one kind (`style` or `image`), in order.
fn loads(doc: &DocumentState, kind: &str) -> Vec<String> {
    doc.load_log
        .iter()
        .filter(|l| l.starts_with(kind))
        .cloned()
        .collect()
}

/// What discovery found: the loads, the sheets and the images.
fn discovered(doc: &DocumentState) -> String {
    let sheets: Vec<_> = doc
        .sheets
        .iter()
        .map(|s| (s.owner, &s.source, s.css(), &s.media, s.base_url.as_str()))
        .collect();
    let mut images: Vec<_> = doc
        .images
        .by_node
        .iter()
        .map(|(node, image)| (*node, image.key.url.as_str(), image.density))
        .collect();
    images.sort_by_key(|(node, _, _)| *node);
    let mut sources: Vec<_> = doc.states.dimension_sources.iter().collect();
    sources.sort();
    let auto: Vec<_> = doc.images.auto.iter().map(|(n, _)| *n).collect();
    format!(
        "styles {:?}\nimages {:?}\nsheets {sheets:?}\nby node {images:?}\n\
         dimension sources {sources:?}\nauto {auto:?}\ntitle {:?}\nbase {}",
        loads(doc, "style"),
        loads(doc, "image"),
        doc.title(),
        doc.base_url(),
    )
}

/// The HTML of a fixture page and its URL.
fn fixture_page(dir: &Path) -> Option<(Url, String)> {
    let fixture: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("fixture.json")).ok()?).ok()?;
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json")).ok()?).ok()?;
    // The manifest's URLs have no fragment; `fixture.json` has the one that
    // was given to `capture`.
    let url = fixture["url"].as_str()?.split('#').next()?;
    let entry = manifest["entries"]
        .as_array()?
        .iter()
        .find(|e| e["url"].as_str() == Some(url))?;
    let charset = entry["headers"].as_array()?.iter().find_map(|h| {
        let (name, value) = (h[0].as_str()?, h[1].as_str()?);
        if !name.eq_ignore_ascii_case("content-type") {
            return None;
        }
        let (_, charset) = value.split_once("charset=")?;
        Some(charset.trim().to_owned())
    });
    let bytes = std::fs::read(dir.join(entry["body"].as_str()?)).ok()?;
    let (text, _) = swb_dom::decode_html_bytes(&bytes, charset.as_deref());
    Some((Url::parse(url).ok()?, text))
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The pages of the fixtures and the layout tests.
fn test_pages() -> Vec<(String, Url, String)> {
    let root = repo_root();
    let mut pages = Vec::new();
    let mut dirs: Vec<_> = std::fs::read_dir(root.join("fixtures/pages"))
        .expect("the fixtures directory")
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    for dir in dirs {
        let (url, text) = fixture_page(&dir)
            .unwrap_or_else(|| panic!("cannot read the fixture {}", dir.display()));
        pages.push((dir.display().to_string(), url, text));
    }
    let mut files: Vec<_> = std::fs::read_dir(root.join("tests/layout"))
        .expect("the layout tests")
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "html"))
        .collect();
    files.sort();
    for file in files {
        let text = std::fs::read_to_string(&file).expect("a layout test");
        let url = Url::from_file_path(file.canonicalize().unwrap()).unwrap();
        pages.push((file.display().to_string(), url, text));
    }
    pages
}

#[test]
fn the_journal_finds_the_loads_of_the_walk() {
    let pages = test_pages();
    assert!(pages.len() > 6, "the fixtures are missing");
    for (name, url, text) in pages {
        let walk = walked(&text, &url);
        let journal = journaled(&text, &url);
        assert_eq!((walk.walks, journal.walks), (1, 0), "{name}");
        assert_eq!(discovered(&walk), discovered(&journal), "{name}");
        assert_eq!(walk.dom.len(), journal.dom.len(), "{name}");
    }
}

#[test]
fn the_document_state_is_static() {
    fn is_static<T: 'static>() {}
    is_static::<DocumentState>();
    is_static::<Box<DocumentState>>();
}

fn html_name(local: swb_dom::LocalName) -> QualName {
    QualName::new(None, ns!(html), local)
}

fn element(doc: &DocumentState, id: &str) -> NodeId {
    doc.dom().element_by_id(id).expect("the element exists")
}

#[test]
fn inserted_and_removed_sheets() {
    let mut doc = walked(
        "<head><style id=s>p{}</style></head><body><p id=p>x</p>",
        &url(),
    );
    doc.update_style();
    assert!(doc.stylist.is_some() && doc.styles.is_some());
    let head = doc.dom().head().unwrap();
    // A link before the style element: its sheet comes first.
    let link = doc.change_dom(|dom| {
        let link = dom.create_element(html_name(local_name!("link")), Vec::new())?;
        dom.set_attr(link, "rel", "stylesheet")?;
        dom.set_attr(link, "href", "a.css")?;
        let first = dom.children(head).next();
        dom.insert_before(head, link, first)?;
        Ok::<_, swb_dom::DomError>(link)
    });
    let link = link.unwrap();
    assert_eq!(loads(&doc, "style"), ["style https://a.test/dir/a.css"]);
    assert_eq!(doc.sheets.len(), 2);
    assert_eq!(doc.sheets.get(0).unwrap().owner, link);
    assert!(doc.sheets_dirty, "a new sheet marks the stylist dirty");
    // A moved link keeps its sheet and does not load again.
    doc.change_dom(|dom| dom.append_child(head, link)).unwrap();
    assert_eq!(doc.sheets.get(1).unwrap().owner, link);
    assert_eq!(loads(&doc, "style").len(), 1);
    // A changed `href` loads the new sheet.
    doc.change_dom(|dom| dom.set_attr(link, "href", "b.css"))
        .unwrap();
    assert_eq!(loads(&doc, "style").len(), 2);
    assert_eq!(
        doc.sheets.get(1).unwrap().source,
        SheetSource::Link(Url::parse("https://a.test/dir/b.css").unwrap())
    );
    // Removed elements take their sheets away.
    let style = element(&doc, "s");
    doc.change_dom(|dom| {
        dom.remove(style);
        dom.remove(link);
    });
    assert_eq!(doc.sheets.len(), 0);
}

#[test]
fn style_text_changes_reparse_only_that_sheet() {
    let mut doc = walked(
        "<style id=a>p{color:red}</style><style id=b>p{margin:0}</style><p id=p>x</p>",
        &url(),
    );
    doc.update_style();
    let rules = |doc: &DocumentState, i: usize| {
        doc.sheets
            .get(i)
            .unwrap()
            .existing_sheet()
            .map(|s| Rc::as_ptr(&s.borrow().rules()[0]))
    };
    let (a, b) = (rules(&doc, 0), rules(&doc, 1));
    assert!(a.is_some() && b.is_some());
    let old = doc
        .sheets
        .get(1)
        .unwrap()
        .existing_sheet()
        .cloned()
        .unwrap();
    let text = doc.dom().children(element(&doc, "b")).next().unwrap();
    doc.change_dom(|dom| dom.set_data(text, "p{margin:1px}"))
        .unwrap();
    assert!(doc.sheets_dirty);
    assert_eq!(doc.sheets.get(1).unwrap().css(), Some("p{margin:1px}"));
    // The old sheet left its owner (a script that holds it sees that).
    assert_eq!(old.borrow().owner, None);
    doc.update_style();
    assert!(!doc.sheets_dirty);
    // The stylist took the change with the kept parse of the first sheet.
    assert_eq!(rules(&doc, 0), a);
    assert!(rules(&doc, 1).is_some_and(|r| Some(r) != b));
}

#[test]
fn a_write_of_the_same_text_gives_a_new_sheet() {
    // Chromium (measured, `style-text-writes`): a write of the children or
    // the data of a `style` element gives a new sheet, also with the same
    // text; a change of another attribute keeps it.
    let mut doc = walked("<style id=a>p{color:red}</style><p id=p>x</p>", &url());
    doc.update_style();
    let style = element(&doc, "a");
    let sheet = |doc: &DocumentState| doc.sheets.get(0).unwrap().existing_sheet().cloned();
    let first = sheet(&doc).unwrap();
    doc.change_dom(|dom| dom.set_attr(style, "title", "t"))
        .unwrap();
    doc.update_style();
    assert!(Rc::ptr_eq(&first, &sheet(&doc).unwrap()));
    let text = doc.dom().children(style).next().unwrap();
    doc.change_dom(|dom| dom.set_data(text, "p{color:red}"))
        .unwrap();
    doc.update_style();
    let second = sheet(&doc).unwrap();
    assert!(!Rc::ptr_eq(&first, &second));
    assert_eq!(first.borrow().owner, None);
    assert_eq!(second.borrow().owner, Some(style));
    // An empty text node appended to the element: a new sheet again.
    doc.change_dom(|dom| {
        let empty = dom.create_text("")?;
        dom.append_child(style, empty)
    })
    .unwrap();
    doc.update_style();
    assert!(!Rc::ptr_eq(&second, &sheet(&doc).unwrap()));
}

#[test]
fn only_the_text_that_scripts_make_counts_as_script_style_data() {
    let mut dom = Document::new();
    dom.set_scripting(true);
    let parser = HtmlParser::new(
        &mut dom,
        "<head><style id=a>p{color:red;top:1px}</style></head><body><p>x",
        true,
    );
    let mut doc = state(dom, Some(parser), &url());
    doc.update_style();
    // The parser's text is free.
    assert_eq!(doc.style_memory.used(), 0);
    let head = doc.dom().head().unwrap();
    let text = "p{color:blue;left:2px}";
    doc.change_dom(|dom| {
        let style = dom.create_element(html_name(local_name!("style")), Vec::new())?;
        let node = dom.create_text(text)?;
        dom.append_child(style, node)?;
        dom.append_child(head, style)
    })
    .unwrap();
    doc.update_style();
    // The estimate of the parsed rule: two declarations, their entries.
    assert!(doc.style_memory.used() > swb_style::cssom::sheet::estimate_style_bytes(text));
    // The sheet that leaves the document gives its bytes back.
    let added = doc.dom().children(head).last().unwrap();
    doc.change_dom(|dom| dom.remove(added));
    assert_eq!(doc.style_memory.used(), 0);
}

#[test]
fn sheets_that_do_not_apply_stay_unparsed() {
    let mut doc = walked(
        "<style id=a media=print>p{color:red}</style><style id=b>p{margin:0}</style>\
         <style id=c media=screen>p{top:0}</style><p>x</p>",
        &url(),
    );
    doc.update_style();
    let made = |doc: &DocumentState, i: usize| doc.sheets.get(i).unwrap().has_sheet();
    assert!(!made(&doc, 0), "media=print is not parsed for the stylist");
    assert!(made(&doc, 1) && made(&doc, 2));
    // A script that reads the sheet makes it (document.styleSheets).
    assert!(doc.script_sheet(0).is_some());
    assert!(made(&doc, 0));
}

#[test]
fn a_flush_after_no_change_does_nothing() {
    let mut doc = walked("<style>.on{color:red}</style><p id=p>x</p>", &url());
    doc.update_style();
    let generation = doc.dom().generation();
    doc.process_changes();
    doc.update_style();
    assert!(doc.styles.is_some() && doc.stylist.is_some());
    assert_eq!(doc.dom().generation(), generation);
    // A class change marks the styles dirty, not the stylist.
    let p = element(&doc, "p");
    doc.change_dom(|dom| dom.set_attr(p, "class", "on"))
        .unwrap();
    assert!(doc.styles.is_none() && doc.stylist.is_some());
    // A change through `dom_mut` waits for the next drain or flush.
    doc.update_style();
    doc.dom_mut().remove_attr(p, "class");
    assert!(doc.styles.is_some());
    doc.update_style();
    let color = doc.styles().unwrap().get(p).unwrap().color;
    assert_eq!(color, swb_style::Rgba::BLACK);
}

#[test]
fn images_follow_their_attributes() {
    let mut doc = walked(
        "<img id=i src=a.png><video id=v poster=p.png></video>",
        &url(),
    );
    let (img, video) = (element(&doc, "i"), element(&doc, "v"));
    assert_eq!(
        loads(&doc, "image"),
        [
            "image https://a.test/dir/p.png",
            "image https://a.test/dir/a.png"
        ]
    );
    // A new `src` loads; the current image stays until it arrives (the
    // HTML pending request).
    doc.change_dom(|dom| dom.set_attr(img, "src", "b.png"))
        .unwrap();
    assert_eq!(doc.images.by_node[&img].key.url.path(), "/dir/a.png");
    assert_eq!(loads(&doc, "image").len(), 3);
    doc.change_dom(|dom| dom.remove_attr(video, "poster"));
    assert!(!doc.images.by_node.contains_key(&video));
    // An inserted picture selects its image with its sources.
    doc.change_dom(|dom| {
        let picture = dom.create_element(html_name(local_name!("picture")), Vec::new())?;
        let source = dom.create_element(html_name(local_name!("source")), Vec::new())?;
        dom.set_attr(source, "srcset", "s.png")?;
        let image = dom.create_element(html_name(local_name!("img")), Vec::new())?;
        dom.set_attr(image, "id", "j")?;
        dom.set_attr(image, "src", "c.png")?;
        dom.append_child(picture, source)?;
        dom.append_child(picture, image)?;
        let body = dom.body().expect("a body");
        dom.append_child(body, picture)
    })
    .unwrap();
    let j = element(&doc, "j");
    assert_eq!(doc.images.by_node[&j].key.url.path(), "/dir/s.png");
    // A changed source selects again (and loads the new image).
    let source = doc.dom().prev_sibling_element(j).unwrap();
    doc.change_dom(|dom| dom.set_attr(source, "srcset", "t.png"))
        .unwrap();
    // A removed image is forgotten.
    doc.change_dom(|dom| dom.remove(img));
    assert!(!doc.images.by_node.contains_key(&img));
    assert_eq!(
        loads(&doc, "image"),
        [
            "image https://a.test/dir/p.png",
            "image https://a.test/dir/a.png",
            "image https://a.test/dir/b.png",
            "image https://a.test/dir/s.png",
            "image https://a.test/dir/t.png",
        ]
    );
}

#[test]
fn title_and_base_url_are_derived_by_generation() {
    let mut doc = walked("<title>One</title><a id=a href=x>x</a>", &url());
    assert_eq!(doc.title(), "One");
    let title = doc
        .dom()
        .find_element(NodeId::DOCUMENT, |e| e.is_html_named(&local_name!("title")))
        .unwrap();
    let text = doc.dom().children(title).next().unwrap();
    doc.change_dom(|dom| dom.set_data(text, " Two  words "))
        .unwrap();
    assert_eq!(doc.title(), "Two words");
    assert!(doc.title.is_current(doc.dom().generation()));
    // A change elsewhere confirms the title without a rebuild.
    let a = element(&doc, "a");
    doc.change_dom(|dom| dom.set_attr(a, "class", "c")).unwrap();
    assert!(doc.title.is_current(doc.dom().generation()));
    assert_eq!(doc.base_url().as_str(), url().as_str());
    doc.change_dom(|dom| {
        let base = dom.create_element(html_name(local_name!("base")), Vec::new())?;
        dom.set_attr(base, "href", "https://b.test/")?;
        let head = dom.head().expect("a head");
        dom.append_child(head, base)
    })
    .unwrap();
    assert_eq!(doc.base_url().as_str(), "https://b.test/");
}

#[test]
fn tree_order_is_rebuilt_after_a_change() {
    let mut doc = walked("<p id=a>a</p><p id=b>b</p>", &url());
    let text = |doc: &DocumentState, id: &str| doc.dom().children(element(doc, id)).next().unwrap();
    let (a, b) = (text(&doc, "a"), text(&doc, "b"));
    let rank = |doc: &mut DocumentState, node| doc.tree_order().rank(node);
    assert!(rank(&mut doc, a) < rank(&mut doc, b));
    // Move the first paragraph after the second.
    let (pa, body) = (element(&doc, "a"), doc.dom().body().unwrap());
    doc.change_dom(|dom| dom.append_child(body, pa)).unwrap();
    assert!(rank(&mut doc, b) < rank(&mut doc, a));
}

#[test]
fn removed_nodes_leave_the_element_states() {
    let mut doc = walked("<input id=i><p id=p>text</p>", &url());
    let (input, p) = (element(&doc, "i"), element(&doc, "p"));
    doc.update_states(|s| {
        s.focus = Some(input);
        s.hover = Some(p);
    });
    doc.change_dom(|dom| {
        dom.remove(input);
        dom.remove(p);
    });
    assert_eq!((doc.states.focus, doc.states.hover), (None, None));
    // Form controls are rebuilt for the new generation.
    assert!(doc.forms.value().get(input).is_none());
}

#[test]
fn a_selection_of_some_images_does_not_scan_all_images() {
    // Every parser step with an image selects it alone; the cost must not
    // grow with the images of the document.
    use std::fmt::Write as _;
    let mut html = String::from("<!DOCTYPE html><body>");
    for k in 0..50 {
        write!(html, "<img src=i{k}.png><script></script>").unwrap();
    }
    let mut dom = Document::new();
    let parser = HtmlParser::new(&mut dom, &html, true);
    let mut doc = state(dom, Some(parser), &url());
    assert_eq!(doc.images.by_url.len(), 50);
    assert_eq!(doc.images.forget_calls, 0);
    // A stop forgets once; the next selection requests the images again.
    doc.stop_loading(&mut swb_text::FontContext::for_tests());
    assert_eq!(doc.images.forget_calls, 1);
    assert!(doc.images.by_url.is_empty());
}

#[test]
fn changes_outside_the_document_keep_the_styles() {
    let mut doc = walked(
        "<style>.on{color:red}</style><p id=p>x</p><template id=t><b>y</b></template>",
        &url(),
    );
    doc.update_style();
    let runs = doc.flushes.style_runs;
    // A detached subtree: built, its attributes and text changed.
    let div = doc
        .change_dom(|dom| {
            let div = dom.create_element(html_name(local_name!("div")), Vec::new())?;
            let span = dom.create_element(html_name(local_name!("span")), Vec::new())?;
            dom.append_child(div, span)?;
            dom.set_attr(span, "class", "on")?;
            let text = dom.create_text("t")?;
            dom.append_child(span, text)?;
            dom.set_data(text, "u")?;
            Ok::<_, swb_dom::DomError>(div)
        })
        .unwrap();
    assert!(doc.styles.is_some(), "a detached change keeps the styles");
    // Template contents are not in the document either.
    let template = element(&doc, "t");
    let contents = doc
        .dom()
        .element(template)
        .and_then(|e| e.template_contents)
        .unwrap();
    let b = doc.dom().children(contents).next().unwrap();
    doc.change_dom(|dom| dom.set_attr(b, "class", "on"))
        .unwrap();
    assert!(
        doc.styles.is_some(),
        "a change in template contents keeps the styles"
    );
    doc.update_style();
    assert_eq!(doc.flushes.style_runs, runs);
    // The insertion of the subtree changes the styles.
    let body = doc.dom().body().unwrap();
    doc.change_dom(|dom| dom.append_child(body, div)).unwrap();
    assert!(doc.styles.is_none());
    // A change in a subtree after its removal in the same drain: the
    // removal was in the document.
    doc.update_style();
    let p = element(&doc, "p");
    doc.change_dom(|dom| {
        dom.remove(p);
        dom.set_attr(p, "class", "on")
    })
    .unwrap();
    assert!(doc.styles.is_none());
}

#[test]
fn a_deep_detached_chain_keeps_the_styles() {
    let mut doc = walked("<p id=p>x</p>", &url());
    doc.update_style();
    // 50,000 levels built top-down: each entry's parent is deeper. The
    // check walks each ancestor once per drain.
    doc.change_dom(|dom| {
        let mut parent = dom.create_element(html_name(local_name!("div")), Vec::new())?;
        for _ in 0..50_000 {
            let child = dom.create_element(html_name(local_name!("div")), Vec::new())?;
            dom.append_child(parent, child)?;
            parent = child;
        }
        Ok::<_, swb_dom::DomError>(())
    })
    .unwrap();
    assert!(doc.styles.is_some());
}

#[test]
fn element_styles_equal_the_full_styles() {
    let html = "<style>body{color:blue} .x{display:none} .x .y{visibility:hidden} \
                p+p{font-size:20px} :root{font-size:10px} b{line-height:2rem}</style>\
                <div class=x><span class=y id=s>a</span></div><p>1</p><p id=q>2<b id=b>3</b></p>";
    let mut doc = walked(html, &url());
    let b = element(&doc, "b");
    let s = element(&doc, "s");
    let q = element(&doc, "q");
    assert!(doc.styles.is_none());
    let one = doc.query_element_style(b).unwrap();
    assert_eq!(doc.flushes.element_style_runs, 1);
    assert_eq!(doc.flushes.style_runs, 0);
    // The ancestors are kept: no second run for `q`.
    let q_style = doc.query_element_style(q).unwrap();
    assert_eq!(doc.flushes.element_style_runs, 1);
    // A descendant of `display: none` gets a style too.
    let hidden = doc.query_element_style(s).unwrap();
    assert_eq!(hidden.visibility, swb_style::Visibility::Hidden);
    doc.update_style();
    let full = doc.styles().unwrap();
    assert_eq!(*one, **full.get(b).unwrap());
    assert_eq!(*q_style, **full.get(q).unwrap());
    assert_eq!(one.font_size, 20.0);
    assert!(full.get(s).is_none());
    let full_b = Arc::clone(full.get(b).unwrap());
    // With current styles the query reads them.
    let again = doc.query_element_style(b).unwrap();
    assert!(Arc::ptr_eq(&again, &full_b));
}

#[test]
fn layout_queries_count_as_forced() {
    let mut doc = walked("<p id=p>x</p>", &url());
    let mut fonts = swb_text::FontContext::for_tests();
    doc.update_layout(&mut fonts);
    assert_eq!((doc.flushes.style_runs, doc.flushes.layout_runs), (1, 1));
    assert_eq!(doc.flushes.forced_layout_runs, 0);
    let p = element(&doc, "p");
    // An attribute that layout may read (ADR 0042 section 6).
    doc.change_dom(|dom| dom.set_attr(p, "id", "a")).unwrap();
    doc.query_layout(&mut fonts);
    doc.query_layout(&mut fonts);
    let f = doc.flushes;
    assert_eq!((f.style_runs, f.layout_runs), (2, 2));
    assert_eq!((f.forced_style_runs, f.forced_layout_runs), (1, 1));
    assert!(f.forced_layout_time <= f.layout_time);
    // A class that no rule names: the targeted restyle changes no style,
    // and the layout stays.
    doc.change_dom(|dom| dom.set_attr(p, "class", "b")).unwrap();
    doc.query_layout(&mut fonts);
    let f = doc.flushes;
    assert_eq!((f.style_runs, f.layout_runs), (3, 2));
    // Both DOM changes took the targeted path.
    assert_eq!(f.dom_restyles.nothing + f.dom_restyles.targeted, 2);
    // A text change always lays out again.
    let text = doc.dom.children(p).next().unwrap();
    doc.change_dom(|dom| dom.set_data(text, "y")).unwrap();
    doc.query_layout(&mut fonts);
    assert_eq!(doc.flushes.layout_runs, 3);
}

// ----- The fetch() calls of scripts (feature 10a) -----

/// A request to `https://{host}.test/{path}`.
fn api_request_to(host: &str, path: &str) -> Request {
    let url = Url::parse(&format!("https://{host}.test/{path}")).unwrap();
    Request::get(url, swb_net::Destination::Other)
}

/// A fetcher that does not answer until it is released (a server that
/// never answers); it counts the requests that reached it.
#[derive(Default)]
struct Hang {
    released: std::sync::atomic::AtomicBool,
    seen: std::sync::atomic::AtomicUsize,
}

impl Hang {
    fn seen(&self) -> usize {
        self.seen.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn release(&self) {
        self.released
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Waits until `count` requests are in the fetcher.
    fn wait_for_seen(&self, count: usize) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while self.seen() < count {
            assert!(std::time::Instant::now() < deadline, "seen {}", self.seen());
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

impl Fetcher for Hang {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        use std::sync::atomic::Ordering::SeqCst;
        self.seen.fetch_add(1, SeqCst);
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while !self.released.load(SeqCst) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(Response {
            url: request.url.clone(),
            status: 200,
            headers: swb_net::Headers::new(),
            body: vec![b'x'; 10],
            redirected: false,
        })
    }
}

/// A document whose loader has the fetcher `hang`.
fn hanging_doc(hang: &Arc<Hang>) -> DocumentState {
    let loader = Rc::new(Loader::new(hang.clone(), 1, Arc::new(|| {})));
    state_with(swb_dom::parse_html("<p>x"), None, &url(), loader)
}

#[test]
fn api_fetches_run_up_to_the_limit_and_the_rest_wait() {
    use crate::request_queue::DOCUMENT_LIMITS;
    const MAX_API_FETCHES: usize = DOCUMENT_LIMITS.places;
    const MAX_QUEUED_API_FETCHES: usize = DOCUMENT_LIMITS.waiting;
    let hang = Arc::new(Hang::default());
    let mut doc = hanging_doc(&hang);
    let total = MAX_API_FETCHES + 6;
    let ids: Vec<u64> = (0..total)
        .map(|i| {
            doc.start_api_fetch(api_request_to(&format!("h{i}"), "r"))
                .unwrap()
        })
        .collect();
    assert_eq!(ids, (1..=total as u64).collect::<Vec<_>>());
    assert_eq!(doc.api_fetches.places(), MAX_API_FETCHES);
    assert_eq!(doc.api_fetches.queued(), 6);
    assert!(doc.has_pending_api_fetches());
    // A queued call that is cancelled leaves the queue.
    doc.cancel_api_fetch(ids[MAX_API_FETCHES + 1]);
    assert_eq!(doc.api_fetches.queued(), 5);
    // A running one that no worker can leave gives up its place when the
    // loader puts another thread in its place: the next request starts and
    // reaches the fetcher while the first eight still hang.
    hang.wait_for_seen(MAX_API_FETCHES);
    doc.cancel_api_fetch(ids[0]);
    assert_eq!(doc.api_fetches.places(), MAX_API_FETCHES);
    assert_eq!(doc.api_fetches.queued(), 4);
    hang.wait_for_seen(MAX_API_FETCHES + 1);
    // The queue is bounded: past its limit a call fails at once.
    let mut doc2 = hanging_doc(&hang);
    for i in 0..MAX_API_FETCHES + MAX_QUEUED_API_FETCHES {
        assert!(
            doc2.start_api_fetch(api_request_to(&format!("q{i}"), "r"))
                .is_some()
        );
    }
    assert!(doc2.start_api_fetch(api_request_to("more", "r")).is_none());
    // Stopping drops all of them.
    doc2.abandon_api_fetches();
    assert!(!doc2.has_pending_api_fetches());
    assert_eq!(doc2.api_fetches.queued(), 0);
    hang.release();
}

/// A fetcher that answers the path `/fast` at once and hangs on the others until it is
/// released.
struct HangExceptFast(Hang);

impl Fetcher for HangExceptFast {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        if request.url.path() == "/fast" {
            return Ok(Response {
                url: request.url.clone(),
                status: 200,
                headers: swb_net::Headers::new(),
                body: b"fast".to_vec(),
                redirected: false,
            });
        }
        self.0.fetch(request)
    }
}

#[test]
fn a_synchronous_request_does_not_wait_behind_the_queued_calls() {
    use crate::request_queue::DOCUMENT_LIMITS;
    let fetcher = Arc::new(HangExceptFast(Hang::default()));
    let loader = Rc::new(Loader::new(fetcher.clone(), 1, Arc::new(|| {})));
    let mut doc = state_with(swb_dom::parse_html("<p>x"), None, &url(), loader);
    // The calls to one host fill its places and four more wait (the other threads stay free).
    for i in 0..DOCUMENT_LIMITS.per_host + 4 {
        doc.start_api_fetch(api_request_to("slow", &format!("{i}")))
            .unwrap();
    }
    assert_eq!(doc.api_fetches.queued(), 4);
    let started = std::time::Instant::now();
    let answer = doc.api_fetch_and_wait(api_request_to("s", "fast"), Duration::from_secs(10));
    assert!(started.elapsed() < Duration::from_secs(5));
    match answer {
        swb_web::WaitedFetch::Answer(completion) => {
            assert_eq!(completion.result.unwrap().body, b"fast");
        }
        _ => panic!("no answer"),
    }
    // The queue is as before; the request took no place in it.
    assert_eq!(doc.api_fetches.queued(), 4);
    fetcher.0.release();
}

#[test]
fn a_synchronous_request_ends_at_its_limit() {
    let hang = Arc::new(Hang::default());
    let mut doc = hanging_doc(&hang);
    let started = std::time::Instant::now();
    let answer = doc.api_fetch_and_wait(api_request_to("s", "silent"), Duration::from_millis(150));
    let waited = started.elapsed();
    assert!(matches!(answer, swb_web::WaitedFetch::Refused));
    assert!(waited >= Duration::from_millis(140), "{waited:?}");
    assert!(waited < Duration::from_secs(5), "{waited:?}");
    // The page is usable: a call after it starts.
    assert!(doc.start_api_fetch(api_request_to("a", "r")).is_some());
    hang.release();
}

#[test]
fn api_fetches_to_one_host_leave_places_for_the_others() {
    const MAX_API_PER_HOST: usize = crate::request_queue::DOCUMENT_LIMITS.per_host;
    let hang = Arc::new(Hang::default());
    let mut doc = hanging_doc(&hang);
    for i in 0..MAX_API_PER_HOST + 4 {
        doc.start_api_fetch(api_request_to("slow", &format!("{i}")))
            .unwrap();
    }
    assert_eq!(doc.api_fetches.places(), MAX_API_PER_HOST);
    assert_eq!(doc.api_fetches.queued(), 4);
    // A request to another host passes the queue of the slow host.
    doc.start_api_fetch(api_request_to("fast", "x")).unwrap();
    assert_eq!(doc.api_fetches.places(), MAX_API_PER_HOST + 1);
    assert_eq!(doc.api_fetches.queued(), 4);
    hang.wait_for_seen(MAX_API_PER_HOST + 1);
    hang.release();
}

#[test]
fn api_fetches_are_limited_by_a_byte_budget() {
    use crate::request_queue::{API_BUDGET, DOCUMENT_LIMITS};
    const MAX_API_FETCHES: usize = DOCUMENT_LIMITS.places;
    let hang = Arc::new(Hang::default());
    let mut doc = hanging_doc(&hang);
    // Fill the places so that the next requests queue.
    for i in 0..MAX_API_FETCHES {
        doc.start_api_fetch(api_request_to(&format!("h{i}"), "r"))
            .unwrap();
    }
    let big = |host: &str| {
        let mut request = api_request_to(host, "post");
        request.method = swb_net::Method::Post;
        request.body = Some(vec![0; 64 << 20]);
        request
    };
    let fits = API_BUDGET / (64 << 20) - 1;
    let ids: Vec<u64> = (0..fits)
        .map(|i| doc.start_api_fetch(big(&format!("b{i}"))).unwrap())
        .collect();
    // The next one does not fit: it fails at once, the queue is unchanged.
    assert!(doc.start_api_fetch(big("late")).is_none());
    assert_eq!(doc.api_fetches.queued(), fits);
    // A cancelled queued request returns its bytes.
    let used = doc.api_fetches.used_bytes();
    doc.cancel_api_fetch(ids[0]);
    assert!(doc.api_fetches.used_bytes() + (64 << 20) <= used + 1024);
    assert!(doc.start_api_fetch(big("again")).is_some());
    // Stopping returns the bytes of the queue.
    hang.wait_for_seen(MAX_API_FETCHES);
    doc.abandon_api_fetches();
    assert!(doc.api_fetches.used_bytes() < 1 << 20);
    hang.release();
}

#[test]
fn a_response_holds_its_bytes_until_the_page_has_it() {
    let hang = Arc::new(Hang::default());
    let mut doc = hanging_doc(&hang);
    doc.start_api_fetch(api_request_to("h", "r")).unwrap();
    hang.release();
    let completion = doc
        .loader
        .recv_timeout(Duration::from_secs(10))
        .expect("the completion");
    assert!(doc.is_api_fetch(completion.id));
    // The request's bytes went back, the response's 10 bytes stay while
    // the completion waits (in the loader's channel or in `arrived`).
    assert_eq!(doc.api_fetches.used_bytes(), 10);
    doc.api_fetch_completed(
        completion.id,
        completion.result,
        completion.kind,
        completion.reservation,
        completion.timing,
        completion.followed,
    );
    assert_eq!(doc.api_fetches.used_bytes(), 10);
    let arrived = doc.take_arrived_api_fetches();
    assert_eq!(arrived.len(), 1);
    drop(arrived);
    assert_eq!(doc.api_fetches.used_bytes(), 0);
    // A completion that is dropped (navigation, abort) returns its bytes.
    doc.start_api_fetch(api_request_to("h", "again")).unwrap();
    let completion = doc
        .loader
        .recv_timeout(Duration::from_secs(10))
        .expect("the completion");
    assert_eq!(doc.api_fetches.used_bytes(), 10);
    drop(completion);
    assert_eq!(doc.api_fetches.used_bytes(), 0);
}

#[test]
fn api_fetches_refuse_urls_the_document_may_not_load() {
    let mut doc = walked("<p>x</p>", &url());
    let file = Url::parse("file:///etc/hostname").unwrap();
    assert!(
        doc.start_api_fetch(Request::get(file, swb_net::Destination::Other))
            .is_none()
    );
    assert!(!doc.has_pending_api_fetches());
}

#[test]
fn finished_image_watches_of_detached_images_make_room() {
    // Review fix of 10b: after the table of watches was full, no image got
    // `load` or `error` any more, although the finished ones belonged to
    // images that the page had dropped.
    let html = "<!DOCTYPE html><body><img id=a src='a.png'><img id=b src='a.png'>\
                <img id=c src='a.png'>";
    let dom = swb_dom::parse_html_with(html, true);
    let find = |dom: &Document, id: &str| {
        dom.find_element(NodeId::DOCUMENT, |e| e.attr("id") == Some(id))
            .unwrap()
    };
    let (a, b, c) = (find(&dom, "a"), find(&dom, "b"), find(&dom, "c"));
    let mut doc = state(dom, None, &url());
    doc.set_watch_limit(3);
    assert!(doc.image_is_watched(a) && doc.image_is_watched(b) && doc.image_is_watched(c));
    let new_image = |doc: &mut DocumentState| {
        doc.change_dom(|dom| {
            let body = dom.body().unwrap();
            let img = dom.create_element(html_name(local_name!("img")), Vec::new())?;
            dom.set_attr(img, "src", "a.png")?;
            dom.append_child(body, img)?;
            Ok::<_, swb_dom::DomError>(img)
        })
        .unwrap()
    };
    // They finish. The table is full of finished watches of images in the
    // document: nothing can go, the next image gets no watch.
    let image = crate::access::ImageKey::no_cors(Url::parse("https://a.test/dir/a.png").unwrap());
    doc.image_done(&image, true);
    let first = new_image(&mut doc);
    assert!(!doc.image_is_watched(first));
    // Two images leave the document: their finished watches go, and a new
    // image is watched (after the cooldown of the failed search).
    doc.change_dom(|dom| {
        dom.remove(a);
        dom.remove(b);
    });
    let mut watched = false;
    for _ in 0..1000 {
        let img = new_image(&mut doc);
        if doc.image_is_watched(img) {
            watched = true;
            break;
        }
    }
    assert!(watched, "no image was watched after two left");
    assert!(!doc.image_is_watched(a) && !doc.image_is_watched(b));
    assert!(doc.image_is_watched(c));
}

/// The state of `html` parsed with scripting on.
fn scripted(html: &str) -> DocumentState {
    let mut dom = swb_dom::parse_html(html);
    dom.set_scripting(true);
    state(dom, None, &url())
}

/// The first element of `doc` with the attribute `name`.
fn with_attr(doc: &DocumentState, name: &str) -> NodeId {
    doc.dom
        .descendants(NodeId::DOCUMENT)
        .find(|&n| doc.dom.element(n).is_some_and(|e| e.attr(name).is_some()))
        .unwrap()
}

/// The check of the deferred lazy images lays out for a new deferred
/// image, a scroll or a viewport change, and not for a DOM change alone
/// (ADR 0032).
#[test]
fn lazy_check_does_not_lay_out_for_a_dom_change() {
    let mut doc = scripted(
        "<body><p id=t>x</p><img loading=lazy style='display:none' src=a.png>\
         <div style='height:9000px'></div><img loading=lazy src=b.png width=5 height=5>",
    );
    let mut fonts = swb_text::FontContext::for_tests();
    // The new deferred images: the first check lays out and starts none
    // (one has no box, one is 9000 px away).
    assert!(doc.has_deferred_images());
    assert!(doc.lazy_due());
    assert!(!doc.release_lazy_images(&mut fonts));
    assert!(!doc.lazy_due());
    let serial = doc.layout_serial;
    assert!(serial > 0);
    assert_eq!(loads(&doc, "image").len(), 0);
    // A change of the text: not due, no layout.
    let text = doc.dom.children(with_attr(&doc, "id")).next().unwrap();
    doc.change_dom(|dom| dom.set_data(text, "y")).unwrap();
    assert!(!doc.lazy_due());
    assert!(!doc.release_lazy_images(&mut fonts));
    assert_eq!(doc.layout_serial, serial);
    // A layout for another reason makes the check due, without a layout of
    // its own.
    doc.update_layout(&mut fonts);
    assert_eq!(doc.layout_serial, serial + 1);
    assert!(doc.lazy_due());
    assert!(!doc.release_lazy_images(&mut fonts));
    assert_eq!(doc.layout_serial, serial + 1);
    assert!(!doc.lazy_due());
    // A scroll to the far image is due and starts its load.
    doc.scroll = swb_layout::Point::new(0.0, 7000.0);
    assert!(doc.lazy_due());
    assert!(doc.release_lazy_images(&mut fonts));
    assert_eq!(loads(&doc, "image").len(), 1);
    assert!(!doc.lazy_due());
}

/// A fetcher that keeps the requests it gets.
#[derive(Default)]
struct Recorder {
    requests: std::sync::Mutex<Vec<Request>>,
}

impl Fetcher for Recorder {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        self.requests.lock().unwrap().push(request.clone());
        Ok(Response {
            url: request.url.clone(),
            status: 200,
            headers: [("content-type", "text/javascript")].into_iter().collect(),
            body: b"1".to_vec(),
            redirected: false,
        })
    }
}

/// A classic script is fetched in the mode `no-cors`; a module script in
/// the mode `cors`, with the credentials mode `same-origin`, or `include`
/// for `crossorigin=use-credentials` (HTML "fetch a module script graph";
/// M9 feature 7).
#[test]
fn module_scripts_are_fetched_in_cors_mode() {
    use swb_net::{CredentialsMode, RequestMode};
    use swb_web::ScriptFetchMode;
    let recorder = Arc::new(Recorder::default());
    let loader = Rc::new(Loader::new(recorder.clone(), 1, Arc::new(|| {})));
    let mut doc = state_with(swb_dom::parse_html("<p>x"), None, &url(), loader);
    let node = NodeId::DOCUMENT;
    assert!(doc.fetch_script(node, "https://b.test/classic.js", ScriptFetchMode::Classic));
    let anonymous = ScriptFetchMode::Module { credentials: false };
    assert!(doc.fetch_script(node, "https://b.test/anonymous.js", anonymous));
    let include = ScriptFetchMode::Module { credentials: true };
    assert!(doc.fetch_script(node, "https://b.test/include.js", include));
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while recorder.requests.lock().unwrap().len() < 3 {
        assert!(
            std::time::Instant::now() < deadline,
            "the requests did not arrive"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let seen: Vec<_> = recorder
        .requests
        .lock()
        .unwrap()
        .iter()
        .map(|r| (r.url.path().to_owned(), r.mode, r.credentials))
        .collect();
    assert_eq!(
        seen,
        [
            (
                "/classic.js".to_owned(),
                RequestMode::NoCors,
                CredentialsMode::Include
            ),
            (
                "/anonymous.js".to_owned(),
                RequestMode::Cors,
                CredentialsMode::SameOrigin
            ),
            (
                "/include.js".to_owned(),
                RequestMode::Cors,
                CredentialsMode::Include
            ),
        ]
    );
}

/// The module fetches of the module map (ADR 0034 sections 8 and 10):
/// `cors` with the credentials of the options; a fetch of `import()` does
/// not delay the `load` event (the document is not loading), but the page's
/// loops wait for it; its result names the fetch id.
#[test]
fn module_map_fetches_and_the_load_event() {
    use crate::resources::ScriptTarget;
    use swb_net::{CredentialsMode, RequestMode};
    use swb_web::ModuleFetch;
    let recorder = Arc::new(Recorder::default());
    let loader = Rc::new(Loader::new(recorder.clone(), 1, Arc::new(|| {})));
    let mut doc = state_with(swb_dom::parse_html("<p>x"), None, &url(), loader);
    assert!(!doc.is_loading());
    let quiet = ModuleFetch {
        credentials: true,
        delays_load: false,
        integrity: None,
    };
    assert!(doc.fetch_module(7, "https://b.test/q.js", quiet));
    assert!(!doc.is_loading());
    assert!(doc.has_pending_api_fetches());
    let loud = ModuleFetch {
        credentials: false,
        delays_load: true,
        integrity: None,
    };
    assert!(doc.fetch_module(8, "https://b.test/l.js", loud));
    assert!(doc.is_loading());
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while recorder.requests.lock().unwrap().len() < 2 {
        assert!(
            std::time::Instant::now() < deadline,
            "the requests did not arrive"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let seen: Vec<_> = recorder
        .requests
        .lock()
        .unwrap()
        .iter()
        .map(|r| (r.url.path().to_owned(), r.mode, r.credentials))
        .collect();
    assert_eq!(
        seen,
        [
            (
                "/q.js".to_owned(),
                RequestMode::Cors,
                CredentialsMode::Include
            ),
            (
                "/l.js".to_owned(),
                RequestMode::Cors,
                CredentialsMode::SameOrigin
            ),
        ]
    );
    let target = ScriptTarget::Module {
        id: 7,
        delays_load: false,
    };
    let mode = swb_web::ScriptFetchMode::Module { credentials: true };
    doc.script_arrived(
        target,
        mode,
        Ok(script_response("text/javascript", false, b"1")),
    );
    let arrived = doc.take_arrived_scripts();
    assert_eq!(arrived.len(), 1);
    assert_eq!(arrived[0].0, target);
    assert_eq!(doc.script_fetches.quiet_in_flight, 0);
}

#[test]
fn a_module_fetch_that_a_script_element_joins_delays_the_load_event() {
    use swb_web::ModuleFetch;
    let recorder = Arc::new(Recorder::default());
    let loader = Rc::new(Loader::new(recorder, 1, Arc::new(|| {})));
    let mut doc = state_with(swb_dom::parse_html("<p>x"), None, &url(), loader);
    let quiet = ModuleFetch {
        credentials: false,
        delays_load: false,
        integrity: None,
    };
    assert!(doc.fetch_module(7, "https://b.test/q.js", quiet.clone()));
    assert!(doc.fetch_module(8, "https://b.test/r.js", quiet));
    assert!(!doc.is_loading());
    // An unknown id changes nothing.
    doc.delay_load_for_module(99);
    assert!(!doc.is_loading());
    doc.delay_load_for_module(7);
    assert!(doc.is_loading());
    assert_eq!(doc.script_fetches.quiet_in_flight, 1);
    // Again: nothing more.
    doc.delay_load_for_module(7);
    assert_eq!(doc.script_fetches.quiet_in_flight, 1);
    // The arrival of the fetch ends the delay (its target is the changed one).
    let target = crate::resources::ScriptTarget::Module {
        id: 7,
        delays_load: true,
    };
    let mode = swb_web::ScriptFetchMode::Module { credentials: false };
    doc.script_arrived(
        target,
        mode,
        Ok(script_response("text/javascript", false, b"1")),
    );
    assert_eq!(doc.script_fetches.quiet_in_flight, 1);
}

fn script_response(content_type: &str, nosniff: bool, body: &[u8]) -> Response {
    let mut headers: swb_net::Headers = [("content-type", content_type)].into_iter().collect();
    if nosniff {
        headers.append("x-content-type-options", "nosniff");
    }
    Response {
        url: Url::parse("https://a.test/m.js").unwrap(),
        status: 200,
        headers,
        body: body.to_vec(),
        redirected: false,
    }
}

/// The type check and the decoding of a module script differ from a classic
/// script's (measured in Chromium, `tools/probes/web-module-scripts.json`,
/// cases `mime-types`, `mime-types-classic`, `encoding`, `encoding-page`).
#[test]
fn module_scripts_need_a_javascript_type_and_decode_as_utf8() {
    use crate::resources::ScriptTarget;
    use swb_web::ScriptFetchMode;
    let mut doc = walked("<p>x", &url());
    doc.encoding = encoding_rs::WINDOWS_1252;
    let module = ScriptFetchMode::Module { credentials: false };
    let node = NodeId::DOCUMENT;
    let mut run = |mode, response| {
        doc.script_arrived(ScriptTarget::Element(node), mode, Ok(response));
        let mut arrived = doc.take_arrived_scripts();
        assert_eq!(arrived.len(), 1);
        arrived.remove(0).1.map(|script| script.source)
    };
    let utf8 = "'\u{e9}'".as_bytes();
    // A classic script of any type that a script may have runs.
    let classic = ScriptFetchMode::Classic;
    assert!(run(classic, script_response("text/plain", false, b"1")).is_some());
    assert!(run(classic, script_response("text/plain", true, b"1")).is_none());
    // A module needs a JavaScript type, with or without `nosniff`.
    for (kind, nosniff, ok) in [
        ("text/javascript", false, true),
        ("text/javascript; charset=utf-8", false, true),
        ("TEXT/JavaScript", true, true),
        ("application/x-javascript", false, true),
        ("text/jscript", false, true),
        ("text/plain", false, false),
        ("text/html", false, false),
        ("application/json", false, false),
        ("application/octet-stream", false, false),
        ("text/javascript-x", false, false),
    ] {
        let got = run(module, script_response(kind, nosniff, b"1")).is_some();
        assert_eq!(got, ok, "{kind}");
    }
    // The text of a module is UTF-8 without a charset (a classic script:
    // the document's encoding), else the charset of the response; a BOM
    // wins.
    let mut source = |mode, kind: &str, body: &[u8]| run(mode, script_response(kind, false, body));
    assert_eq!(source(module, "text/javascript", utf8).unwrap(), "'\u{e9}'");
    assert_eq!(
        source(classic, "text/javascript", utf8).unwrap(),
        "'\u{c3}\u{a9}'"
    );
    assert_eq!(
        source(module, "text/javascript; charset=iso-8859-1", utf8).unwrap(),
        "'\u{c3}\u{a9}'"
    );
    let with_bom = [b"\xef\xbb\xbf".as_slice(), utf8].concat();
    assert_eq!(
        source(module, "text/javascript; charset=iso-8859-1", &with_bom).unwrap(),
        "'\u{e9}'"
    );
}

/// An image with `sizes="auto"` that is not deferred does not make the
/// check due.
#[test]
fn lazy_check_ignores_auto_sized_images_that_are_not_deferred() {
    let mut doc = scripted(
        "<body><img sizes=auto srcset='a.png 100w, b.png 200w' width=50 height=50>\
         <img loading=lazy src=c.png width=5 height=5 style='display:none'>",
    );
    let mut fonts = swb_text::FontContext::for_tests();
    assert!(doc.lazy_due());
    doc.release_lazy_images(&mut fonts);
    assert!(!doc.lazy_due());
    // A change of `loading` starts the deferred load: nothing is deferred
    // and nothing is due.
    let img = with_attr(&doc, "loading");
    doc.change_dom(|dom| dom.set_attr(img, "loading", "eager"))
        .unwrap();
    assert!(!doc.has_deferred_images());
    assert!(!doc.lazy_due());
}

/// Attaches an open shadow root to the element `id` with `markup`.
fn attach(doc: &mut DocumentState, id: &str, markup: &str) -> NodeId {
    let host = element(doc, id);
    doc.change_dom(|dom| {
        let init = swb_dom::ShadowRootInit {
            mode: swb_dom::ShadowRootMode::Open,
            slot_assignment: swb_dom::SlotAssignment::Named,
            delegates_focus: false,
            clonable: false,
            serializable: false,
        };
        let root = dom.attach_shadow(host, init, false).unwrap();
        let fragment = swb_dom::parse_fragment(dom, host, markup).unwrap();
        dom.append_child(root, fragment).unwrap();
        root
    })
}

/// ADR 0036 section 5: the sheets of a shadow tree apply to it; roots with
/// equal lists of sheets share one scoped stylist; a change of a sheet in a
/// root (its text, a script's `insertRule`, a `<style>` added) replaces the
/// stylist of that root.
#[test]
fn shadow_sheets_share_scoped_stylists() {
    let mut doc = walked(
        "<div id=a></div><div id=b></div><div id=c></div><div id=d></div><span id=l>l</span>",
        &url(),
    );
    let same = "<style>span{color:rgb(0,128,0)}</style><span id=s>s</span>";
    let ra = attach(&mut doc, "a", same);
    let rb = attach(&mut doc, "b", same);
    let rc = attach(&mut doc, "c", same);
    attach(&mut doc, "d", "<span id=s>no sheet</span>");
    doc.update_style();
    let scopes = |doc: &DocumentState| doc.stylist.as_ref().unwrap().scope_count();
    assert_eq!(scopes(&doc), 1);
    let color = |doc: &DocumentState, root: NodeId| {
        let span = doc
            .dom()
            .descendants(root)
            .find(|&n| doc.dom().element(n).and_then(|e| e.id()) == Some("s"))
            .unwrap();
        doc.styles().unwrap().get(span).unwrap().color
    };
    let green = swb_style::Rgba::rgb(0, 128, 0);
    let black = swb_style::Rgba::rgb(0, 0, 0);
    assert_eq!(color(&doc, ra), green);
    assert_eq!(color(&doc, rc), green);
    let light = element(&doc, "l");
    assert_eq!(doc.styles().unwrap().get(light).unwrap().color, black);
    // Only the parse of the first root's sheet was made.
    let made = |doc: &DocumentState| {
        doc.sheets
            .iter()
            .filter(|s| s.existing_sheet().is_some())
            .count()
    };
    assert_eq!(made(&doc), 1);
    // A new text in one root: its own stylist.
    let style_c = doc.dom().children(rc).next().unwrap();
    let text_c = doc.dom().children(style_c).next().unwrap();
    doc.change_dom(|dom| dom.set_data(text_c, "span{color:rgb(0,0,255)}"))
        .unwrap();
    assert!(!doc.stylist_is_current());
    doc.update_style();
    assert_eq!(scopes(&doc), 2);
    assert_eq!(color(&doc, rc), swb_style::Rgba::rgb(0, 0, 255));
    assert_eq!(color(&doc, rb), green);
    // A rule that a script inserts into the first root's sheet: that sheet
    // is only the same as itself.
    let sheet = doc.script_sheet_in(ra, 0).unwrap();
    swb_style::cssom::sheet::StyleSheet::insert_rule(&sheet, "span{font-size:30px}", 1).unwrap();
    doc.invalidate_style();
    doc.update_style();
    assert_eq!(scopes(&doc), 3);
    let size = |doc: &DocumentState, root: NodeId| {
        let span = doc
            .dom()
            .descendants(root)
            .find(|&n| doc.dom().element(n).is_some_and(|e| e.id() == Some("s")))
            .unwrap();
        doc.styles().unwrap().get(span).unwrap().font_size
    };
    assert_eq!(size(&doc, ra), 30.0);
    assert_eq!(size(&doc, rb), 16.0);
    // A `<style>` removed from a root: the root has no stylist.
    let style_b = doc.dom().children(rb).next().unwrap();
    doc.change_dom(|dom| dom.remove(style_b));
    assert!(!doc.stylist_is_current());
    doc.update_style();
    assert_eq!(color(&doc, rb), black);
}

/// ADR 0036 section 12: the scoped stylists and the parsed sheets of shadow
/// trees count in the document's style memory; past it, a root gets no
/// rules.
#[test]
fn shadow_sheets_count_in_the_style_memory() {
    let mut doc = walked("<div id=a></div><div id=b></div>", &url());
    let ra = attach(&mut doc, "a", "<style>p{color:red}</style><p>x</p>");
    doc.update_style();
    assert_eq!(doc.stylist.as_ref().unwrap().scope_count(), 1);
    let used = doc.style_memory.used();
    assert!(used > swb_style::SCOPE_BYTES, "{used}");
    // Dropping the stylist returns the scoped stylist's bytes; the parsed
    // sheet stays.
    doc.invalidate_style();
    assert!(doc.style_memory.used() < used);
    let _ = ra;
    // A memory that is full: the next root's sheet is not parsed.
    let rest = doc.style_memory.free();
    let _hold = doc.style_memory.reserve(rest, "test").unwrap();
    let rb = attach(&mut doc, "b", "<style>b{color:red}</style><b>x</b>");
    doc.update_style();
    assert_eq!(doc.stylist.as_ref().unwrap().scope_count(), 0);
    let sheet = doc.script_sheet_in(rb, 0).unwrap();
    assert!(sheet.borrow().rules().is_empty(), "not parsed");
}

/// A constructed sheet of the document with `text`, for the lists of
/// adopted sheets.
fn constructed(doc: &DocumentState, text: &str) -> swb_style::cssom::sheet::SheetRef {
    use swb_style::cssom::sheet::StyleSheet;
    let base = doc.base_url.value().clone();
    let media = swb_css::MediaQueryList::default();
    let sheet = StyleSheet::construct(&doc.style_memory, false, base, media, false);
    StyleSheet::replace_rules(&sheet, text);
    sheet
}

/// ADR 0036 section 6: the document's adopted sheets come after its own
/// sheets, in the order of the list, each once at its last place, and join
/// its layer order (the specification's order at each build); disabled
/// sheets and sheets whose media do not match do not apply.
#[test]
fn adopted_sheets_of_the_document() {
    let mut doc = walked(
        "<style>p{color:rgb(255,0,0)} @layer x, y;</style><p id=p>p</p>",
        &url(),
    );
    let color = |doc: &DocumentState| {
        let p = element(doc, "p");
        doc.styles().unwrap().get(p).unwrap().color
    };
    let green = swb_style::Rgba::rgb(0, 128, 0);
    let blue = swb_style::Rgba::rgb(0, 0, 255);
    let a = constructed(&doc, "p{color:rgb(0,128,0)}");
    let b = constructed(&doc, "p{color:rgb(0,0,255)}");
    let set = |doc: &mut DocumentState, sheets: &[&swb_style::cssom::sheet::SheetRef]| {
        let list = doc.adopted.list_mut(&doc.dom, NodeId::DOCUMENT).unwrap();
        *list = sheets.iter().map(|s| Rc::clone(s)).collect();
        doc.invalidate_style();
        doc.update_style();
    };
    set(&mut doc, &[&a]);
    assert_eq!(color(&doc), green);
    set(&mut doc, &[&b, &a, &b]);
    assert_eq!(color(&doc), blue);
    set(&mut doc, &[&a, &b, &a]);
    assert_eq!(color(&doc), green);
    b.borrow_mut().disabled = true;
    set(&mut doc, &[&a, &b]);
    assert_eq!(color(&doc), green);
    a.borrow_mut().media = swb_css::MediaQueryList::parse_str("print");
    set(&mut doc, &[&a, &b]);
    assert_eq!(color(&doc), swb_style::Rgba::rgb(255, 0, 0));
    // The layers join the document's: its statement orders `x` before `y`.
    let layers = constructed(
        &doc,
        "@layer y{p{color:rgb(0,0,255)}} @layer x{p{color:rgb(0,128,0)}}",
    );
    let statement = constructed(&doc, "@layer y, x;");
    set(&mut doc, &[&statement, &layers]);
    // The document's `p{color:red}` is unlayered and wins over both layers.
    assert_eq!(color(&doc), swb_style::Rgba::rgb(255, 0, 0));
    let p = element(&doc, "p");
    doc.change_dom(|dom| dom.set_attr(p, "class", "c")).unwrap();
    let only_layers = constructed(
        &doc,
        "@layer y{.c{color:rgb(0,0,255)!important}} @layer x{.c{color:rgb(0,128,0)!important}}",
    );
    set(&mut doc, &[&only_layers]);
    // `!important` reverses the layer order: `x` (first) wins.
    assert_eq!(color(&doc), green);
}

/// ADR 0036 section 6: a shadow root's adopted sheets come after the sheets
/// of its elements; roots that adopt the same sheets share one scoped
/// stylist; a root that moves to another document and back has no adopted
/// sheets; a list of a node that is no root any more goes.
#[test]
fn adopted_sheets_of_shadow_roots() {
    let mut doc = walked(
        "<div id=a></div><div id=b></div><div id=c></div><span id=l>l</span>",
        &url(),
    );
    let ra = attach(
        &mut doc,
        "a",
        "<style>span{color:rgb(255,0,0)}</style><span id=s>s</span>",
    );
    let rb = attach(&mut doc, "b", "<span id=s>s</span>");
    let rc = attach(&mut doc, "c", "<span id=s>s</span>");
    let green = constructed(&doc, "span{color:rgb(0,128,0)}");
    for root in [ra, rb, rc] {
        doc.adopted
            .list_mut(&doc.dom, root)
            .unwrap()
            .push(Rc::clone(&green));
    }
    doc.invalidate_style();
    doc.update_style();
    let color = |doc: &DocumentState, root: NodeId| {
        let span = doc
            .dom()
            .descendants(root)
            .find(|&n| doc.dom().element(n).and_then(|e| e.id()) == Some("s"))
            .unwrap();
        doc.styles().unwrap().get(span).unwrap().color
    };
    let g = swb_style::Rgba::rgb(0, 128, 0);
    assert_eq!(color(&doc, ra), g);
    assert_eq!(color(&doc, rb), g);
    assert_eq!(color(&doc, rc), g);
    // The light span gets nothing; `rb` and `rc` share a stylist.
    let light = element(&doc, "l");
    assert_eq!(
        doc.styles().unwrap().get(light).unwrap().color,
        swb_style::Rgba::rgb(0, 0, 0)
    );
    assert_eq!(doc.stylist.as_ref().unwrap().scope_count(), 2);
    // The host of `rc` goes to another document and back.
    let host = element(&doc, "c");
    let body = doc.dom().parent(host).unwrap();
    doc.change_dom(|dom| {
        let other = dom.create_node(swb_dom::NodeData::Document).unwrap();
        dom.adopt(host, other).unwrap();
        dom.append_child(body, host).unwrap();
    });
    doc.update_style();
    assert_eq!(color(&doc, rc), swb_style::Rgba::rgb(0, 0, 0));
    assert!(doc.adopted.list_mut(&doc.dom, rc).unwrap().is_empty());
    assert!(doc.adopted.list_mut(&doc.dom, host).is_none());
    // A root that was not connected at the last build gets its sheets when
    // its host is inserted (a DOM change keeps the stylist otherwise).
    let host_b = element(&doc, "b");
    doc.change_dom(|dom| dom.remove(host_b));
    doc.invalidate_style();
    doc.update_style();
    assert!(doc.stylist.is_some());
    doc.change_dom(|dom| dom.append_child(body, host_b).unwrap());
    doc.update_style();
    assert_eq!(color(&doc, rb), g);
}

/// A script `scrollTo` on a viewport without a layout (no fragments) keeps
/// the offset and stops a running scroll (it did before the snap path took
/// the call over; ADR 0077 section 13).
#[test]
fn scroll_container_without_a_layout_keeps_the_viewport_offset() {
    use crate::scroll_animation::{Motion, StartAt};
    use swb_layout::Point;
    use swb_web::ScrollMotion;
    let mut doc = walked("<body>x</body>", &url());
    assert!(doc.fragments.is_none());
    doc.scroll_animations.start(
        NodeId::DOCUMENT,
        Point::new(0.0, 0.0),
        Point::new(0.0, 500.0),
        Motion::Smooth,
        StartAt::NextFrame,
    );
    assert!(doc.scroll_animations.target(NodeId::DOCUMENT).is_some());
    let (at, moved) = doc.scroll_container(
        NodeId::DOCUMENT,
        Point::new(0.0, 300.0),
        crate::snap::SnapFrom::Position,
        ScrollMotion::Instant,
    );
    assert!(moved);
    assert_eq!(at, Point::new(0.0, 300.0));
    assert_eq!(doc.scroll, Point::new(0.0, 300.0));
    assert!(doc.scroll_animations.target(NodeId::DOCUMENT).is_none());
}
