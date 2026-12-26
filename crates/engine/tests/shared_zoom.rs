//! Pages that share the zoom of each host (the tabs of the macOS window, ADR
//! 0063 section 6).

mod common;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use common::{html_response, new_page, on_page_thread};
use swb_engine::{Page, Size, ZoomHosts};
use swb_net::{Fetcher, NetError, Request, Response};

/// Serves a small page at every URL: a zoom belongs to a host, which the page
/// of `common::OnePage` does not have.
struct Site;

impl Fetcher for Site {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        Ok(html_response(request, 200, b"<p>a".to_vec()))
    }
}

/// A page of the window of 400 x 300 CSS px at 2 device px per CSS px, with
/// the zooms of `hosts`.
fn open(hosts: &ZoomHosts) -> Page {
    let window = Size::new(400.0, 300.0);
    let mut page = new_page(Arc::new(Site), 1, window);
    page.share_zooms(hosts.clone());
    page.set_viewport(window, 2.0);
    page.navigate("http://zoom.test/".parse().expect("a URL"));
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    page
}

#[test]
fn a_second_page_has_the_zoom_of_its_host_once() {
    on_page_thread(|| {
        let hosts = ZoomHosts::default();
        let mut first = open(&hosts);
        assert!(first.set_zoom(2.0));
        let mut second = open(&hosts);
        for page in [&first, &second] {
            assert_eq!((page.zoom(), page.scale()), (2.0, 4.0));
            assert_eq!(page.viewport(), Size::new(200.0, 150.0));
        }
        // The first page shows the change of the second one when it is told to.
        assert!(second.set_zoom(1.0));
        assert_eq!(first.zoom(), 2.0);
        first.refresh_zoom();
        assert_eq!((first.zoom(), first.scale()), (1.0, 2.0));
        assert!(hosts.to_map().is_empty(), "100 % is not kept");
    });
}

#[test]
fn zooms_from_a_file_are_checked() {
    let zooms = [("a", 1.5), ("b", 1.0), ("c", 99.0), ("d", f64::NAN)];
    let zooms: HashMap<String, f64> = zooms.map(|(h, z)| (h.to_owned(), z)).into();
    let kept = ZoomHosts::new(zooms).to_map();
    assert_eq!(kept, HashMap::from([("a".to_owned(), 1.5)]));
}
