//! What a document tells the page about its frames (ADR 0031 sections 2
//! and 4): the `iframe` elements that the journal drain saw inserted,
//! removed or changed ([`FrameChanges`]), the content boxes of the
//! `iframe` elements after a layout (the frames' viewports), and the
//! declarative refresh of a frame document (`<meta http-equiv=refresh>`).
//! The page keeps the frame tree (`crate::frames`) and acts on these.

use std::collections::HashMap;
use std::sync::Arc;

use swb_css::ColorScheme;
use swb_dom::{Document, NodeId, is_html_whitespace, local_name};
use swb_layout::{BoxContent, FragmentRef, Size};
use swb_net::{Request, RequestId, Reservation, Url};

use super::DocumentState;
use crate::frames::Sandbox;

/// The changes of `iframe` elements since the page last took them, in the
/// order of the journal. A moved `iframe` is in both lists: its frame is
/// destroyed and made again (HTML "removing steps" and "insertion steps").
#[derive(Debug, Default)]
pub(crate) struct FrameChanges {
    /// `iframe` elements in inserted subtrees.
    pub(crate) inserted: Vec<NodeId>,
    /// `iframe` elements in removed subtrees.
    pub(crate) removed: Vec<NodeId>,
    /// The sets of `src` or `srcdoc` of `iframe` elements (HTML "process the
    /// iframe attributes").
    pub(crate) attributes: Vec<FrameAttributeSet>,
    /// True after a walk of the whole document (an incomplete journal):
    /// the page compares its frames with the `iframe` elements of the
    /// document.
    pub(crate) rescan: bool,
}

/// One set of `src` or `srcdoc` of an `iframe`. The page acts on it after the
/// task, and the navigation has the sandboxing flags of the set (measured, case
/// `scripted-sandbox-timing`), so it comes with the flags of that moment.
#[derive(Debug)]
pub(crate) struct FrameAttributeSet {
    pub(crate) node: NodeId,
    /// The flags of the `sandbox` attribute at the set, without the parent's.
    pub(crate) sandbox: Sandbox,
}

impl FrameChanges {
    /// True if nothing changed.
    pub(crate) fn is_empty(&self) -> bool {
        !self.rescan
            && self.inserted.is_empty()
            && self.removed.is_empty()
            && self.attributes.is_empty()
    }
}

/// A declarative refresh of a frame document (HTML "shared declarative
/// refresh steps"): the delay in seconds and the URL to load.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Refresh {
    pub(crate) delay_s: f64,
    pub(crate) url: Url,
}

impl Refresh {
    /// The refresh of a document whose delay starts at the page time `now`.
    pub(crate) fn due(self, now: f64) -> DueRefresh {
        DueRefresh {
            time: now + self.delay_s * 1000.0,
            url: self.url,
            short: self.delay_s <= MAX_SHORT_DELAY_S,
        }
    }
}

/// A declarative refresh that waits for its time.
pub(crate) struct DueRefresh {
    /// The page time of the navigation.
    pub(crate) time: f64,
    pub(crate) url: Url,
    /// The delay is so short that the new page takes the place of the history
    /// entry.
    pub(crate) short: bool,
}

/// The longest delay in seconds of a [`DueRefresh::short`] refresh (measured
/// in Chromium: 1 replaces the entry, 2 does not).
const MAX_SHORT_DELAY_S: f64 = 1.0;

/// The longest delay of a refresh that swb keeps (a day): a larger value
/// never acts in a session.
const MAX_REFRESH_DELAY_S: f64 = 86_400.0;

impl DocumentState {
    /// Takes the changes of `iframe` elements since the last call.
    pub(crate) fn take_frame_changes(&mut self) -> FrameChanges {
        std::mem::take(&mut self.frame_changes)
    }

    /// True if the page has `iframe` changes to take.
    pub(crate) fn has_frame_changes(&self) -> bool {
        !self.frame_changes.is_empty()
    }

    /// The document as the source of a navigation (a link, a form, a write to a `location`):
    /// its own URL, also for `about:blank`, which is the source of the referrer of the target.
    pub(crate) fn navigation_initiator(&self) -> crate::referrer::Initiator {
        crate::referrer::Initiator {
            origin: self.origin(),
            url: self.cookie_url().clone(),
            policy: self.referrer_policy,
            partition: self.cache_partition(),
        }
    }

    /// The part of the HTTP cache that the document's requests use: the site
    /// of the top-level document, and the document's own site if it is another
    /// one. `None` for an opaque origin, which shares nothing.
    fn cache_partition(&self) -> Option<Arc<str>> {
        let own = swb_net::site_text(&self.origin())?;
        match &self.storage_partition {
            swb_web::StoragePartition::FirstParty => Some(own.into()),
            swb_web::StoragePartition::Top(top) => Some(format!("{top}|{own}").into()),
            swb_web::StoragePartition::Unavailable => None,
        }
    }

    /// The document as the source of its own requests (subresources, `fetch()`, workers; see
    /// [`DocumentState::navigation_initiator`] for navigations):
    /// an `about:blank` document has no URL to tell, though its navigations name its
    /// creator's (measured, case `referrer-frame-blank`; a `srcdoc` document gives the
    /// parent's URL).
    pub(crate) fn request_initiator(&self) -> crate::referrer::Initiator {
        let mut initiator = self.navigation_initiator();
        if self.url.as_str() == "about:blank" {
            initiator.url = self.url.clone();
        }
        initiator
    }

    /// Starts the request of a subresource of the document: the initiator
    /// is the document's origin, the site for cookies the document's
    /// (frames), and the completion carries the document's client.
    pub(crate) fn start_subresource(&self, request: Request) -> RequestId {
        let mut request = request.with_site_for_cookies(self.site_for_cookies.clone());
        self.request_initiator().sign(&mut request);
        self.attach_blob(&mut request);
        if let Some(budget) = &self.body_budget
            && request.reservation.is_none()
        {
            // A frame document's bodies that the page has not taken yet
            // count against the page (a reservation of 0 bytes always fits;
            // the worker grows it by the body).
            request.reservation = Reservation::new(budget, 0);
        }
        self.loader.start_for(self.client, request)
    }

    /// The content box sizes of the `iframe` elements of the current
    /// layout (the viewports of their frames; ADR 0031 section 4). Empty
    /// without a layout.
    pub(crate) fn frame_boxes(&self) -> HashMap<NodeId, Size> {
        let mut boxes = HashMap::new();
        let Some(fragments) = &self.fragments else {
            return boxes;
        };
        fragments.walk(|fragment, _| {
            if let FragmentRef::Box(b) = fragment
                && let BoxContent::Frame(node) = b.content
            {
                let r = b.border_rect;
                let width =
                    r.width - b.border.left - b.border.right - b.padding.left - b.padding.right;
                let height =
                    r.height - b.border.top - b.border.bottom - b.padding.top - b.padding.bottom;
                // An element with several boxes (it cannot have them) keeps
                // the first.
                boxes
                    .entry(node)
                    .or_insert_with(|| Size::new(width.max(0.0), height.max(0.0)));
            }
        });
        boxes
    }

    /// The serial number of the current layout (it grows with each).
    pub(crate) fn layout_serial(&self) -> u64 {
        self.layout_serial
    }

    /// The content box of the `iframe` element `node` in this document's
    /// coordinates (the viewport of its frame; scroll offsets not applied),
    /// as the display list has it; `None` if the element has no box.
    pub(crate) fn frame_item_rect(
        &mut self,
        node: NodeId,
        fonts: &mut swb_text::FontContext,
    ) -> Option<swb_layout::Rect> {
        self.update_display_list(fonts);
        self.display_list
            .as_ref()?
            .items
            .iter()
            .find_map(|item| match item {
                swb_paint::DisplayItem::Frame { node: n, rect, .. } if *n == node => Some(*rect),
                _ => None,
            })
    }

    /// The value of a form control (the `value` IDL attribute); `None` for
    /// other elements.
    pub fn control_value(&self, node: NodeId) -> Option<String> {
        self.forms.value().value(&self.dom, node)
    }

    /// The checkedness of a checkbox or radio button, or the selectedness
    /// of an option; `None` for other elements.
    pub fn control_checked(&self, node: NodeId) -> Option<bool> {
        self.forms.value().checked(node)
    }

    /// The style, layout and display list runs of the document since it was
    /// created.
    pub fn flush_counters(&self) -> crate::FlushCounters {
        self.flushes
    }

    /// The used color scheme of the element `node` (CSS Color Adjustment 1
    /// §2.1); light for an element without a style.
    pub(crate) fn used_color_scheme(&mut self, node: NodeId) -> ColorScheme {
        let value = self
            .styles
            .as_ref()
            .and_then(|s| s.get(node))
            .and_then(|s| s.color_scheme.clone());
        // The meta element counts only for `normal`.
        let page = if value.is_none() {
            self.page_color_schemes()
        } else {
            None
        };
        swb_style::used_color_scheme(value.as_deref(), page.as_deref(), self.view.color_scheme)
    }

    /// The used color scheme of the root element.
    pub(crate) fn root_color_scheme(&mut self) -> ColorScheme {
        match self.dom.document_element() {
            Some(root) => self.used_color_scheme(root),
            None => ColorScheme::Light,
        }
    }

    /// The page's supported color schemes (HTML "the `color-scheme` meta
    /// name"): the first `meta` element in `head` with that name whose
    /// non-empty `content` is a valid value.
    /// <https://html.spec.whatwg.org/multipage/semantics.html#meta-color-scheme>
    fn page_color_schemes(&mut self) -> Option<Arc<str>> {
        let generation = self.dom.generation();
        if let Some((at, schemes)) = &self.page_color_schemes
            && *at == generation
        {
            return schemes.clone();
        }
        let dom = &self.dom;
        let schemes = dom
            .document_element()
            .into_iter()
            .flat_map(|root| dom.children(root))
            .find(|&n| dom.is_html_element(n, &local_name!("head")))
            .into_iter()
            .flat_map(|head| dom.children(head))
            .filter(|&n| dom.is_html_element(n, &local_name!("meta")))
            .filter_map(|n| dom.element(n))
            .filter(|e| {
                e.attr("name")
                    .is_some_and(|v| v.eq_ignore_ascii_case("color-scheme"))
            })
            .filter_map(|e| e.attr("content"))
            .find_map(swb_style::parse_meta_color_scheme)
            .flatten();
        self.page_color_schemes = Some((generation, schemes.clone()));
        schemes
    }

    /// The default text color of a frame document: the root's used color
    /// scheme decides it (`CanvasText`), and scoped to frames, because the
    /// rendering of the top-level document does not use color schemes (ADR
    /// 0031 section 4). True if the styles must be computed again.
    pub(crate) fn update_canvas_text(&mut self) -> bool {
        let dark = self.root_color_scheme() == ColorScheme::Dark;
        match self.stylist.as_mut() {
            Some(stylist) if stylist.dark_canvas_text() != dark => {
                stylist.set_dark_canvas_text(dark);
                true
            }
            _ => false,
        }
    }

    /// Starts the refresh of the document at the page time `now`: its timer, if it has one.
    /// `header` is the `Refresh` header of its response if it has not been set yet.
    pub(crate) fn start_refresh(&mut self, now: f64, header: Option<String>) -> Option<DueRefresh> {
        if header.is_some() {
            self.refresh_header = header;
        }
        self.refresh_seen = self.declarative_refresh();
        self.refresh_update = None;
        self.refresh_seen.clone().map(|r| r.due(now))
    }

    /// The declarative refresh of the document: the `meta` elements whose `http-equiv` is
    /// `refresh` (ASCII case-insensitive) and whose `content` parses each start a timer, and
    /// the header `Refresh` too; the shortest delay fires first (at equal delays the later
    /// in tree order, the element after the header; measured in Chromium 148, cases
    /// `refresh-meta-two-*`, `refresh-meta-first-*`, `refresh-header-*`). The URL of the
    /// header does not depend on a `base` element.
    pub(crate) fn declarative_refresh(&self) -> Option<Refresh> {
        let dom = &self.dom;
        let header = self.refresh_header.as_deref();
        let header = header.and_then(|value| parse_refresh(value, &self.url, &self.url));
        let meta = dom
            .descendants(NodeId::DOCUMENT)
            .filter(|&n| dom.is_html_element(n, &local_name!("meta")))
            .filter_map(|n| dom.element(n))
            .filter(|e| {
                e.attr("http-equiv")
                    .is_some_and(|v| v.eq_ignore_ascii_case("refresh"))
            })
            .filter_map(|e| parse_refresh(e.attr("content")?, &self.url, self.base_url()))
            .reduce(|first, next| {
                if next.delay_s <= first.delay_s {
                    next
                } else {
                    first
                }
            });
        match (header, meta) {
            (Some(header), Some(meta)) if meta.delay_s <= header.delay_s => Some(meta),
            (header, meta) => header.or(meta),
        }
    }
}

/// The connected `iframe` elements of the document (also in shadow trees),
/// in shadow-including tree order.
pub(crate) fn iframes_in(dom: &Document) -> Vec<NodeId> {
    dom.shadow_including_descendants(NodeId::DOCUMENT)
        .filter(|&n| dom.is_html_element(n, &local_name!("iframe")))
        .collect()
}

/// Parses the `content` of a refresh (HTML "shared declarative refresh
/// steps", steps 1 to 11): a non-negative number of seconds (digits and an
/// optional fraction, which is ignored), then optionally `;` or `,` and a
/// URL, which may start with `url=` (any case) and may be quoted. Without
/// a URL the document refreshes itself (`document_url`); the URL is parsed
/// against `base`.
/// <https://html.spec.whatwg.org/multipage/semantics.html#shared-declarative-refresh-steps>
pub(crate) fn parse_refresh(content: &str, document_url: &Url, base: &Url) -> Option<Refresh> {
    let rest = content.trim_start_matches(is_html_whitespace);
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let after_digits = &rest[digits..];
    // Step 6: the integer part; a value with no digits is allowed only if a
    // fraction follows (".5" is 0 seconds).
    if digits == 0 && !after_digits.starts_with('.') {
        return None;
    }
    let delay_s = if digits == 0 {
        0.0
    } else {
        rest[..digits].parse::<f64>().unwrap_or(f64::MAX)
    };
    // Step 7: skip digits and dots.
    let after_number = after_digits.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    let delay_s = delay_s.min(MAX_REFRESH_DELAY_S);
    let mut tail = after_number.trim_start_matches(is_html_whitespace);
    if tail.is_empty() {
        return Some(Refresh {
            delay_s,
            url: document_url.clone(),
        });
    }
    // Step 11: the separator is `;`, `,` or white space (measured: `0 s2.html`
    // navigates); anything else ends the parse.
    if !after_number.starts_with(|c: char| c == ';' || c == ',' || is_html_whitespace(c)) {
        return None;
    }
    tail = tail
        .strip_prefix([';', ','])
        .unwrap_or(tail)
        .trim_start_matches(is_html_whitespace);
    if tail.is_empty() {
        return Some(Refresh {
            delay_s,
            url: document_url.clone(),
        });
    }
    // `url=` (any case), with optional white space around `=`.
    if tail.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("url"))
        && let Some(after) = tail.get(3..)
        && let Some(value) = after
            .trim_start_matches(is_html_whitespace)
            .strip_prefix('=')
    {
        tail = value.trim_start_matches(is_html_whitespace);
    }
    // A quoted URL ends at the matching quote.
    let url_text = match tail.chars().next() {
        Some(quote @ ('"' | '\'')) => {
            let inner = &tail[1..];
            inner.split(quote).next().unwrap_or(inner)
        }
        _ => tail.trim_end_matches(is_html_whitespace),
    };
    let url = base.join(url_text).ok()?;
    Some(Refresh { delay_s, url })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        Url::parse(s).expect("a valid URL")
    }

    /// The refresh of a document of `html` with the header `header`.
    fn refresh_of(html: &str, header: Option<&str>) -> Option<(f64, String)> {
        let mut doc = crate::document::tests::walked(html, &url("http://a.test/dir/p.html"));
        doc.refresh_header = header.map(str::to_owned);
        let refresh = doc.declarative_refresh()?;
        Some((refresh.delay_s, refresh.url.to_string()))
    }

    #[test]
    fn the_shortest_delay_of_the_elements_and_the_header_wins() {
        let meta = |c: &str| format!("<meta http-equiv=Refresh content='{c}'>");
        let at = |delay: f64, path: &str| Some((delay, format!("http://a.test/dir/{path}")));
        // An element that does not parse does not count; the later of equal delays wins.
        let html = meta("x;url=a") + &meta("0;url=b") + &meta("0;url=c");
        assert_eq!(refresh_of(&html, None), at(0.0, "c"));
        // The shortest delay wins, in any order.
        let html = meta("2;url=a") + &meta("1;url=b");
        assert_eq!(refresh_of(&html, None), at(1.0, "b"));
        let html = meta("1;url=a") + &meta("2;url=b");
        assert_eq!(refresh_of(&html, None), at(1.0, "a"));
        // The header: the element wins an equal delay; its URL ignores `base`.
        let html = meta("1;url=m") + "<base href=http://b.test/x/>";
        assert_eq!(
            refresh_of(&html, Some("1;url=h")),
            Some((1.0, "http://b.test/x/m".to_owned()))
        );
        assert_eq!(refresh_of(&html, Some("0;url=h")), at(0.0, "h"));
        assert_eq!(refresh_of("<p>x", Some("junk")), None);
        assert_eq!(refresh_of("<p>x", Some("-1;url=h")), None);
        assert_eq!(refresh_of("<p>x", Some("3")), at(3.0, "p.html"));
    }

    #[test]
    fn refresh_contents() {
        let doc = url("http://a.test/dir/page.html");
        let parse = |s: &str| parse_refresh(s, &doc, &doc);
        let at = |delay_s: f64, u: &str| {
            Some(Refresh {
                delay_s,
                url: url(u),
            })
        };
        assert_eq!(parse("0"), at(0.0, "http://a.test/dir/page.html"));
        assert_eq!(parse(" 5 "), at(5.0, "http://a.test/dir/page.html"));
        assert_eq!(parse("3.7"), at(3.0, "http://a.test/dir/page.html"));
        assert_eq!(parse(".5"), at(0.0, "http://a.test/dir/page.html"));
        assert_eq!(
            parse("1; url=next.html"),
            at(1.0, "http://a.test/dir/next.html")
        );
        assert_eq!(
            parse("1,URL = 'q.html'x"),
            at(1.0, "http://a.test/dir/q.html")
        );
        assert_eq!(parse("0;\"/top\""), at(0.0, "http://a.test/top"));
        assert_eq!(parse("2;"), at(2.0, "http://a.test/dir/page.html"));
        assert_eq!(parse("x"), None);
        assert_eq!(parse(""), None);
        assert_eq!(parse("1 x"), at(1.0, "http://a.test/dir/x"));
        assert_eq!(parse("0 url=s2.html"), at(0.0, "http://a.test/dir/s2.html"));
        assert_eq!(parse("1x"), None);
        assert_eq!(
            parse("99999999999999999999999"),
            at(MAX_REFRESH_DELAY_S, "http://a.test/dir/page.html")
        );
    }
}
