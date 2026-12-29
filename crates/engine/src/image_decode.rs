//! Decoding the images of a page away from its thread (ADR 0188).
//!
//! The decode of a photo takes 10 to 100 ms and more. When a scroll brings in a row of
//! them, the thread of the page did one after the other before it could draw again. The
//! request of an image names the decode as its work instead ([`swb_net::Prepare`]): the
//! loader does it on another thread, and the image arrives decoded. Until then the
//! request runs, so scripts and layout see an image that loads a little longer.
//!
//! - Only a page that paints frames in real time does it (the window). A run without a
//!   window has no frame to keep, and in virtual time the order of the loads must not
//!   depend on threads.
//! - An SVG image is left to the page: its decode is short and takes from the document's
//!   count of spans, in the order of the loads.
//! - The images of frame documents have a budget for the whole page. The decode takes its
//!   share first and the page takes it over with the image, so that small files that declare large images
//!   cannot pass it on the threads. An image without room is left to the page, which
//!   makes room or refuses it.

use std::sync::Arc;
use std::time::Instant;

use swb_net::{ByteBudget, Prepare, Prepared, Reservation, Response, Url};
use swb_paint::{CountBudget, DecodedImage, ImageError};

/// An image that another thread decoded.
pub(crate) struct DecodedFile {
    pub(crate) image: Result<DecodedImage, ImageError>,
    /// The share of the budget for its pixels, which the page takes over with the image.
    pub(crate) held: Option<Arc<Reservation>>,
}

impl DecodedFile {
    /// The image in what the loader prepared.
    pub(crate) fn of(prepared: Option<Prepared>) -> Option<DecodedFile> {
        prepared?.downcast().ok().map(|file| *file)
    }
}

/// The decode of the image at `url` as work for the loader. `budget`: that of the images
/// of frame documents, for the image of one. `place`: the size in device px of the box for
/// an image that shows soon, whose reduced copies are made too ([`DecodedImage::reduce_for`]).
pub(crate) fn work(
    url: Url,
    budget: Option<Arc<ByteBudget>>,
    place: Option<(f32, f32)>,
) -> Prepare {
    Prepare::new(move |response| {
        if !response.is_success() {
            return None;
        }
        // The formats with pixels; an SVG image has no such size.
        let (width, height) = swb_paint::raster_size(&response.body)?;
        let essence = response.content_type().map(|c| c.essence);
        if essence.as_deref() == Some(swb_paint::SVG_MIME_TYPE) {
            return None;
        }
        let held = match &budget {
            Some(budget) => {
                let bytes = u64::from(width) * u64::from(height) * 4;
                Some(Reservation::new(budget, usize::try_from(bytes).ok()?)?)
            }
            None => None,
        };
        let image = decode(&url, response, &CountBudget::default());
        if let (Ok(image), Some(place)) = (&image, place) {
            image.reduce_for(place);
        }
        // A broken file gives its share back at once.
        let held = held.filter(|_| image.is_ok());
        Some(Box::new(DecodedFile { image, held }))
    })
}

/// Decodes the image in `response`, which was loaded for `url`. The content type selects
/// SVG; raster formats are recognized from the data. SVG images take from `counting`, the
/// budget of the document.
pub(crate) fn decode(
    url: &Url,
    response: &Response,
    counting: &CountBudget,
) -> Result<DecodedImage, ImageError> {
    let content_type = response.content_type();
    let essence = content_type.as_ref().map(|c| c.essence.as_str());
    let started = Instant::now();
    #[cfg(test)]
    DECODES.set(DECODES.get() + 1);
    let decoded = swb_paint::decode_in_document(&response.body, essence, counting);
    if log::log_enabled!(log::Level::Debug) {
        // A `data:` URL can be long.
        let shown: String = url.as_str().chars().take(120).collect();
        log::debug!(
            "decoded image {shown}: {} bytes in {:.1?} on {}",
            response.body.len(),
            started.elapsed(),
            std::thread::current().name().unwrap_or("a thread")
        );
    }
    decoded
}

#[cfg(test)]
thread_local! {
    /// The images that this thread decoded.
    static DECODES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use swb_layout::Size;
    use swb_net::{Fetcher, NetError, Request};
    use swb_paint::Pixmap;
    use swb_text::FontContext;

    use super::*;
    use crate::access::ImageKey;
    use crate::resources::{ImageState, Images};
    use crate::{Page, PageConfig};

    const WAIT: Duration = Duration::from_secs(20);

    /// A PNG file of `width` x 10 px in one color.
    fn png(width: u32, blue: u8) -> Vec<u8> {
        let mut pixels = Pixmap::new(width, 10).unwrap();
        for pixel in pixels.data_mut().as_chunks_mut::<4>().0 {
            *pixel = [200, 0, blue, 255];
        }
        pixels.encode_png().unwrap()
    }

    fn response(url: &Url, status: u16, kind: &str, body: Vec<u8>) -> Response {
        Response {
            url: url.clone(),
            status,
            headers: [("content-type", kind)].into_iter().collect(),
            body,
            redirected: false,
        }
    }

    const SVG: &str = "<svg xmlns='http://www.w3.org/2000/svg' width='30' height='10'><rect width='30' height='10' fill='green'/></svg>";

    /// A page with an image of each way in: an element, a background, a preload, a frame,
    /// an address with the data; and one that is no image, one that is missing, one SVG.
    struct Site;

    impl Fetcher for Site {
        fn fetch(&self, request: &Request) -> Result<Response, NetError> {
            let url = &request.url;
            if url.scheme() == "data" {
                return Ok(response(url, 200, "image/png", png(70, 70)));
            }
            let (status, kind, body) = match url.path() {
                "/" => (
                    200,
                    "text/html",
                    b"<!doctype html><link rel=preload as=image href=/40.png>\
                      <style>img, div { display: block } div { height: 10px; background: url(/50.png) }</style>\
                      <img src=/20.png><img src=/40.png><img src=/image.svg><img src=/text.png>\
                      <img src=/missing.png><img src='data:image/png;base64,AA=='><div></div>\
                      <iframe src=/frame width=100 height=40></iframe>"
                        .to_vec(),
                ),
                "/frame" => (200, "text/html", b"<img src=/60.png>".to_vec()),
                "/image.svg" => (200, swb_paint::SVG_MIME_TYPE, SVG.as_bytes().to_vec()),
                "/text.png" => (200, "image/png", b"no image".to_vec()),
                path => match path.trim_matches(|c: char| !c.is_ascii_digit()).parse::<u8>() {
                    Ok(width) => (200, "image/png", png(width.into(), width)),
                    Err(_) => (404, "image/png", png(20, 0)),
                },
            };
            Ok(response(url, status, kind, body))
        }
    }

    /// The pixels of the loaded page, and how many images its thread decoded.
    fn load(window: bool) -> (Vec<u8>, usize) {
        let config = PageConfig {
            fetcher: Arc::new(Site),
            notify: Arc::new(|| {}),
            network_threads: 2,
            scripts_allowed: false,
        };
        let size = Size::new(200.0, 200.0);
        let mut page = Page::new(config, FontContext::for_tests(), size, 1.0);
        page.set_paints_frames(window);
        page.navigate(Url::parse("https://example.com/").unwrap());
        DECODES.set(0);
        assert!(page.wait_until_loaded(WAIT));
        let mut pixels = Pixmap::new(200, 200).unwrap();
        page.render(&mut pixels);
        (pixels.data().to_vec(), DECODES.get())
    }

    /// The images are the same. In a window the thread of the page decodes the SVG image
    /// and looks at the file that is no image; without one it decodes the 5 others too.
    #[test]
    fn the_page_of_a_window_decodes_no_pixels() {
        let (expected, all) = load(false);
        let (pixels, own) = load(true);
        assert!(pixels == expected, "other pixels");
        assert_eq!((all, own), (7, 2));
        let red = |pixels: &[u8]| {
            pixels
                .chunks(4)
                .filter(|p| p[0] == 200 && p[1] == 0)
                .count()
        };
        // 5 images with 10 rows; the background repeats over the 184 px of its box.
        assert_eq!(red(&pixels), 10 * (20 + 40 + 60 + 70 + 184));
    }

    #[test]
    fn the_page_takes_over_the_share_of_the_decode() {
        let url = Url::parse("https://example.com/a.png").unwrap();
        let image = response(&url, 200, "image/png", png(100, 1));
        let budget = ByteBudget::new(7_000);
        let work = work(url.clone(), Some(Arc::clone(&budget)), Some((50.0, 50.0)));
        let file = DecodedFile::of(work.run_now(&image)).unwrap();
        assert_eq!(budget.used(), 4_000);
        // No room for another one: the page decides.
        assert!(work.run_now(&image).is_none());
        assert_eq!(budget.used(), 4_000);
        // The page has no moment without the share.
        let mut images = Images::default();
        images.attach_budget(Arc::clone(&budget), Arc::default(), Arc::default());
        let key = ImageKey::no_cors(url);
        let decoded = Arc::new(file.image.unwrap());
        assert_eq!(decoded.raster().map(Pixmap::width), Some(100));
        images
            .by_url
            .insert(key.clone(), ImageState::Loaded(decoded));
        assert!(images.admit_with(&key, image.body.len(), file.held));
        assert_eq!(budget.used(), 4_000);
        drop(images);
        assert_eq!(budget.used(), 0);
    }

    /// The header says 100 x 10 px, the pixels are missing.
    #[test]
    fn a_broken_file_holds_nothing() {
        let url = Url::parse("https://example.com/a.png").unwrap();
        let mut file = png(100, 1);
        file.truncate(file.len() - 24);
        assert_eq!(swb_paint::raster_size(&file), Some((100, 10)));
        let budget = ByteBudget::new(7_000);
        let work = work(url.clone(), Some(Arc::clone(&budget)), None);
        let file = DecodedFile::of(work.run_now(&response(&url, 200, "image/png", file))).unwrap();
        assert!(file.image.is_err());
        assert_eq!(budget.used(), 0);
    }
}
