//! SVG images on canvases: `drawImage`, `createPattern` and `createImageBitmap` draw them at the
//! size at which they show, and `naturalWidth` and `naturalHeight` follow the default sizing.
//! The values are those of Chrome 159.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use swb_engine::{Page, Size, Url};
use swb_net::{Fetcher, NetError, Request, Response};

mod common;
use common::{finish_loading, new_page, on_page_thread, value};

/// The red quarter at the top left and the blue one at the bottom right.
fn quarters(attributes: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" {attributes}><rect width="50%" height="50%" fill="red"/><rect x="50%" y="50%" width="50%" height="50%" fill="blue"/></svg>"#
    )
}

#[derive(Default)]
struct Site(HashMap<String, String>);

impl Fetcher for Site {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let url = request.url.to_string();
        let (body, kind) = if request.url.path() == "/page.html" {
            ("<!DOCTYPE html><p>x</p>".to_owned(), "text/html")
        } else {
            let body = self.0.get(&url).cloned();
            let body = body.ok_or_else(|| NetError::NotInFixture(request.url.clone()))?;
            (body, "image/svg+xml")
        };
        Ok(Response {
            url: request.url.clone(),
            status: 200,
            headers: [("content-type", kind)].into_iter().collect(),
            body: body.into_bytes(),
            redirected: false,
        })
    }
}

/// `draw(name, f)`: the size of the image, and the boxes of the red and of the blue pixels after
/// `f(context, image)`.
const HELPERS: &str = r"
    window.c = document.createElement('canvas'); c.width = 400; c.height = 300;
    window.load = src => new Promise(done => { const i = new Image(); i.onload = () => done(i); i.onerror = () => done(null); i.src = src; });
    window.boxes = g => {
        const d = g.getImageData(0, 0, 400, 300).data; const b = {};
        for (let y = 0; y < 300; y++) for (let x = 0; x < 400; x++) {
            const i = (y * 400 + x) * 4; if (!d[i + 3]) continue;
            const k = d[i] > 128 ? 'r' : 'b'; const o = b[k] = b[k] || [x, y, x, y];
            o[0] = Math.min(o[0], x); o[1] = Math.min(o[1], y); o[2] = Math.max(o[2], x + 1); o[3] = Math.max(o[3], y + 1);
        }
        return [b.r ? b.r.join() : '', b.b ? b.b.join() : ''].join(' ');
    };
    window.draw = async (name, f) => {
        const i = await load('https://app.test/' + name + '.svg'); const g = c.getContext('2d'); g.reset();
        try { await f(g, i); } catch (e) { return e.name + ': ' + e.message; }
        return [i.width, i.height, boxes(g)].join();
    }; 0";

fn page() -> Page {
    let mut site = Site::default();
    for (name, attributes) in [
        ("both", r#"width="20" height="40""#),
        ("box", r#"viewBox="0 0 2 4""#),
        ("none", ""),
        ("width", r#"width="20""#),
        ("width-box", r#"width="20" viewBox="0 0 2 4""#),
        ("height-box", r#"height="20" viewBox="0 0 2 4""#),
        ("percent", r#"width="100%" height="100%" viewBox="0 0 2 4""#),
        ("zero", r#"width="0" height="0""#),
    ] {
        let url = format!("https://app.test/{name}.svg");
        site.0.insert(url, quarters(attributes));
    }
    let other = "https://else.test/both.svg".to_owned();
    site.0.insert(other, quarters(r#"width="20" height="40""#));
    let mut page = new_page(Arc::new(site), 3, Size::new(600.0, 400.0));
    page.set_javascript(true);
    page.navigate(Url::parse("https://app.test/page.html").unwrap());
    finish_loading(&mut page, Duration::from_secs(20));
    value(&mut page, HELPERS);
    page
}

#[test]
fn an_svg_image_draws_at_its_size_on_the_canvas() {
    on_page_thread(|| {
        let mut page = page();
        // Three, five and nine arguments, a scaled context, and a pattern.
        let calls = [
            "g.drawImage(i, 10, 20)",
            "g.drawImage(i, 10, 20, 100, 50)",
            "g.drawImage(i, 0, 0, 10, 10, 0, 0, 100, 100)",
            "g.scale(2, 3), g.drawImage(i, 1, 1)",
            "g.fillStyle = g.createPattern(i, 'no-repeat'), g.fillRect(0, 0, 400, 300)",
        ];
        for (name, size, expected) in [
            (
                "both",
                "20,40",
                [
                    "10,20,20,40 20,40,30,60",
                    "10,20,60,45 60,45,110,70",
                    "0,0,100,100 ",
                    "2,3,22,63 22,63,42,123",
                    "0,0,10,20 10,20,20,40",
                ],
            ),
            // Without a size of its own, the image takes the size of the canvas. (Without a
            // `viewBox` as well, the percentages of the content are of 100 px in `usvg`, not of
            // the size of the image: roadmap.)
            (
                "box",
                "75,150",
                [
                    "10,20,85,170 85,170,160,300",
                    "10,20,60,45 60,45,110,70",
                    "0,0,100,100 ",
                    "2,3,152,300 ",
                    "0,0,75,150 75,150,150,300",
                ],
            ),
            (
                "width-box",
                "20,40",
                [
                    "10,20,20,40 20,40,30,60",
                    "10,20,60,45 60,45,110,70",
                    "0,0,100,100 ",
                    "2,3,22,63 22,63,42,123",
                    "0,0,10,20 10,20,20,40",
                ],
            ),
            (
                "height-box",
                "10,20",
                [
                    "10,20,15,30 15,30,20,40",
                    "10,20,60,45 60,45,110,70",
                    "0,0,50,100 ",
                    "2,3,12,33 12,33,22,63",
                    "0,0,5,10 5,10,10,20",
                ],
            ),
        ] {
            for (call, boxes) in calls.iter().zip(expected) {
                assert_eq!(
                    value(&mut page, &format!("draw('{name}', (g, i) => ({call}))")),
                    format!(r#""{size},{boxes}""#),
                    "{name}: {call}"
                );
            }
        }
    });
}

#[test]
fn an_svg_image_without_a_size_of_its_own_needs_one() {
    on_page_thread(|| {
        let mut page = page();
        // `naturalWidth` and `naturalHeight`.
        assert_eq!(
            value(
                &mut page,
                "Promise.all(['percent', 'zero'].map(async n => { const i = await load('https://app.test/' + n + '.svg'); return [i.naturalWidth, i.naturalHeight]; }))"
            ),
            "[[75,150],[0,0]]"
        );
        let bitmap = |page: &mut Page, name: &str, options: &str| {
            value(
                page,
                &format!(
                    "draw('{name}', async (g, i) => {{ const b = await createImageBitmap(i{options}); g.drawImage(b, 0, 0); }})"
                ),
            )
        };
        let unsized_image = "\"InvalidStateError: Failed to execute 'createImageBitmap' on 'Window': The image element contains an SVG image without natural dimensions, and no resize options are specified.\"";
        assert_eq!(
            bitmap(&mut page, "both", ""),
            "\"20,40,0,0,10,20 10,20,20,40\""
        );
        assert_eq!(
            bitmap(&mut page, "both", ", {resizeWidth: 40}"),
            "\"20,40,0,0,20,40 20,40,40,80\""
        );
        assert_eq!(
            bitmap(&mut page, "both", ", {resizeWidth: 40, resizeHeight: 20}"),
            "\"20,40,0,0,20,10 20,10,40,20\""
        );
        assert_eq!(
            bitmap(&mut page, "both", ", 0, 0, 10, 10"),
            "\"20,40,0,0,10,10 \""
        );
        for name in ["box", "none", "width-box", "percent"] {
            assert_eq!(bitmap(&mut page, name, ""), unsized_image);
            assert_eq!(
                bitmap(&mut page, name, ", {resizeWidth: 40}"),
                unsized_image
            );
        }
        assert_eq!(
            bitmap(&mut page, "zero", ""),
            "\"InvalidStateError: Failed to execute 'createImageBitmap' on 'Window': The image source's width is 0.\""
        );
        // Nothing to draw, and no error.
        assert_eq!(
            value(&mut page, "draw('zero', (g, i) => g.drawImage(i, 0, 0))"),
            "\"0,0, \""
        );
    });
}

#[test]
fn an_svg_image_of_another_origin_taints_the_canvas() {
    on_page_thread(|| {
        let mut page = page();
        assert_eq!(
            value(
                &mut page,
                "(async () => { const out = []; for (const host of ['app', 'else']) { const g = c.getContext('2d'); g.reset(); \
                 g.drawImage(await load(`https://${host}.test/both.svg`), 0, 0); \
                 try { g.getImageData(0, 0, 1, 1); out.push('clean'); } catch (e) { out.push(e.name); } } return out; })()"
            ),
            r#"["clean","SecurityError"]"#
        );
    });
}

/// A draw of a tiny part of an image at a large size asks for a rendering of many pixels: it has
/// a bound, and the drawing scales what is there.
#[test]
fn a_large_magnification_of_an_svg_image_has_a_bound() {
    on_page_thread(|| {
        let mut page = page();
        assert_eq!(
            value(
                &mut page,
                "draw('both', (g, i) => { g.drawImage(i, 0, 0, 1e-9, 1e-9, 0, 0, 100, 100); \
                 g.scale(1e6, 1e6); g.drawImage(i, 0, 0); })"
            ),
            r#""20,40,0,0,400,300 ""#
        );
    });
}
