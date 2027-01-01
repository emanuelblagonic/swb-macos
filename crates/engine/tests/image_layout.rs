//! An image that arrives keeps the layout of its document if the layout read
//! nothing of its size that is different now (ADR 0189). Each case shows an
//! image in another layout: first without the image, then with it. The check
//! mode compares a layout that stayed with a new one, box by box
//! (`paint_check.rs`), and the counter of layouts says which of the cases kept
//! it, so that a rule that keeps nothing fails too.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use swb_engine::{Page, Size, Url};
use swb_net::{Fetcher, NetError, Request, Response};

mod common;
use common::{html_response, new_page, on_page_thread};

type Gate = Arc<(Mutex<bool>, Condvar)>;

/// A site with one page, whose image `i` waits for the gate.
struct Gated {
    html: String,
    image: Option<&'static str>,
    gate: Gate,
}

impl Fetcher for Gated {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        if request.url.path() != "/i" {
            return Ok(html_response(request, 200, self.html.as_bytes().to_vec()));
        }
        let (open, opened) = &*self.gate;
        let mut ready = open.lock().unwrap();
        while !*ready {
            ready = opened.wait(ready).unwrap();
        }
        let Some(image) = self.image else {
            return Ok(html_response(request, 404, Vec::new()));
        };
        let mut response = html_response(request, 200, image.as_bytes().to_vec());
        response.headers.set("content-type", "image/svg+xml");
        Ok(response)
    }
}

/// The images: with a size (2 to 1), with only a ratio, with no size at all, and
/// one that fails.
const IMAGES: [Option<&str>; 4] = [
    Some(r#"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="60"/>"#),
    Some(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 10"/>"#),
    Some(r#"<svg xmlns="http://www.w3.org/2000/svg"/>"#),
    None,
];

/// The number of layouts that the arrival of `image` causes in the page `body`.
/// With `restyle`, colors change before and after it, with no frame between: the
/// layout is set aside when the image comes.
fn layouts_of_an_arrival(body: &str, image: Option<&'static str>, restyle: bool) -> u32 {
    let gate = Gate::default();
    let fetcher = Gated {
        html: format!(
            "<!DOCTYPE html><style>body{{margin:0;width:400px}}img{{border:1px solid}}\
             .a p{{color:red}}.b p{{color:blue}}</style>\
             <p>before</p>{body}<p>after</p>"
        ),
        image,
        gate: Arc::clone(&gate),
    };
    let mut page = new_page(Arc::new(fetcher), 2, Size::new(400.0, 300.0));
    page.navigate(Url::parse("http://site.test/page.html").unwrap());
    let started = Instant::now();
    while page.fragments().is_none() && started.elapsed() < Duration::from_secs(20) {
        page.process_network();
        page.pump();
        page.update_layout();
    }
    draw(&mut page);
    let before = page.flush_counters().layout_runs;
    let checks = swb_engine::paint_checks();
    if restyle {
        set_class(&mut page, "a");
    }
    {
        let (open, opened) = &*gate;
        *open.lock().unwrap() = true;
        opened.notify_all();
    }
    if restyle {
        while page.is_loading() && started.elapsed() < Duration::from_secs(20) {
            page.process_network();
        }
        set_class(&mut page, "b");
    }
    assert!(page.wait_until_loaded(Duration::from_secs(20)), "{body}");
    draw(&mut page);
    let layouts = page.flush_counters().layout_runs - before;
    // The check mode compared the layout that stayed.
    assert!(layouts > 0 || swb_engine::paint_checks() > checks, "{body}");
    layouts
}

fn set_class(page: &mut Page, class: &str) {
    page.change_dom(|dom| {
        let body = dom.body().unwrap();
        dom.set_attr(body, "class", class).unwrap();
    });
}

fn draw(page: &mut Page) {
    assert!(page.screenshot(false).is_ok());
}

/// The layout does not depend on the image.
const KEEPS: [&str; 12] = [
    "<img src=i style='width:80px;height:50px'>",
    "<img src=i style='display:block;width:80px;height:50px;max-width:100%'>",
    "<div style='height:90px'><img src=i style='display:block;width:100%;height:100%'></div>",
    "<div style='position:relative;height:90px'>\
     <img src=i style='position:absolute;inset:0;width:100%;height:100%;object-fit:cover'></div>",
    "<div style='position:relative;padding-top:50%'>\
     <img src=i style='position:absolute;width:100%;height:100%'></div>",
    "<img src=i style='float:left;width:80px;height:50px'>text",
    "<div style='display:grid;grid-template-columns:100px 1fr'>\
     <img src=i style='width:80px;height:50px;min-width:0;min-height:0'><p>text</div>",
    "<img src=i style='contain:size;contain-intrinsic-size:70px 40px'>",
    "<video poster=i style='width:80px;height:50px'></video>",
    "<div style='position:relative;height:90px'>\
     <video poster=i style='position:absolute;width:100%;height:100%'></video></div>",
    "<div style='display:none'><img src=i></div>",
    "<div style='background:url(i);height:50px'></div>",
];

/// The layout depends on the image, or on more than the rule can say.
const OTHERS: [&str; 21] = [
    "<img src=i>",
    "<img src=i style='display:block;width:100%'>",
    "<img src=i style='display:block;width:100%;height:auto' width=200 height=100>",
    "<img src=i style='display:block;width:100%;height:auto' width=200 height=150>",
    "<img src=i style='height:50px'>",
    "<img src=i style='width:80px;aspect-ratio:1'>",
    "<img src=i style='width:80px;aspect-ratio:auto 1'>",
    "<img src=i style='max-width:50px;max-height:50px'>",
    "<img src=i style='min-width:200px;min-height:20px'>",
    "<img src=i style='float:left'>text",
    "<div style='float:left'><img src=i style='width:100%;height:50px'></div>",
    "<div style='display:inline-block'><img src=i style='width:80px;height:50px'>text</div>",
    "<div style='position:relative;height:90px'><img src=i style='position:absolute;height:100%'></div>",
    "<div style='display:flex'><img src=i><p>text</div>",
    "<div style='display:flex'><img src=i style='width:300px;height:50px'><p>a_long_word_here</div>",
    "<div style='display:flex'><img src=i style='flex:1;min-width:0;height:50px'><p>text</div>",
    "<div style='display:flex;flex-direction:column;height:90px'>\
     <img src=i style='width:80px;height:200px'><p>text</div>",
    "<div style='display:flex;flex-direction:column;width:90px'>\
     <img src=i style='width:80px;height:50px;min-height:0;flex:none'><p>text</div>",
    "<div style='display:grid;grid-template-columns:auto 1fr'><img src=i><p>text</div>",
    "<table><td><img src=i style='width:100%;height:50px'><td>text</table>",
    "<video poster=i></video>",
];

#[test]
fn an_image_that_changes_nothing_keeps_the_layout() {
    swb_engine::set_restyle_check(true);
    on_page_thread(|| {
        for body in KEEPS {
            for image in IMAGES {
                for restyle in [false, true] {
                    let layouts = layouts_of_an_arrival(body, image, restyle);
                    // An `img` that fails gets other boxes (ADR 0224).
                    let fails = image.is_none() && body.contains("<img") && !body.contains("none");
                    assert_eq!(layouts, u32::from(fails), "{body} {image:?} {restyle}");
                }
            }
        }
    });
}

#[test]
fn a_layout_that_stays_is_the_layout_with_the_image() {
    swb_engine::set_restyle_check(true);
    on_page_thread(|| {
        let mut kept = Vec::new();
        for (case, body) in OTHERS.into_iter().enumerate() {
            for (kind, image) in IMAGES.into_iter().enumerate() {
                let layouts = [false, true].map(|r| layouts_of_an_arrival(body, image, r));
                assert_eq!(layouts[0] == 0, layouts[1] == 0, "{body} {image:?}");
                if layouts[0] == 0 {
                    kept.push((case, kind));
                }
            }
        }
        eprintln!("kept: {kept:?}");
        // The attributes give the ratio of the image, so its arrival is no news.
        assert!(kept.contains(&(2, 0)) && kept.contains(&(2, 1)));
        // The image has another ratio than the attributes.
        assert!(!kept.contains(&(3, 0)));
        assert!(!kept.contains(&(0, 0)) && !kept.contains(&(20, 0)));
    });
}
