//! [`HeadSeen`]: the URL of the response head of a document request, seen
//! before the body (M24 step 6a fix, ADR 0063 section 3).
//!
//! A navigation's request is fetched whole: the page gets its completion
//! when the body has arrived. Chromium commits the navigation when the
//! headers arrive, so a zoom key during the wait for the body already
//! belongs to the new document's host. The fetcher that reads the head
//! ([`HttpClient`](crate::network)) notes it here; the page looks at it
//! when a zoom changes. No wake-up is needed: nothing waits for it.

use std::sync::{Mutex, PoisonError};

use crate::headers::Headers;
use url::Url;

/// The URL of the final response head of one request, once it has arrived.
#[derive(Default)]
pub struct HeadSeen {
    url: Mutex<Option<Url>>,
}

impl HeadSeen {
    /// Notes the head of a response to `url`: a redirect (a 3xx status with
    /// a `Location`) and a status that gives no document (204 and 205) are
    /// not the head of a document and are not noted.
    pub(crate) fn note(&self, url: &Url, status: u16, headers: &Headers) {
        let redirect = (300..400).contains(&status) && headers.get("location").is_some();
        if redirect || status == 204 || status == 205 {
            return;
        }
        *self.url.lock().unwrap_or_else(PoisonError::into_inner) = Some(url.clone());
    }

    /// Notes a head by URL alone (for a fetcher that is not the network's).
    pub fn note_url(&self, url: &Url) {
        *self.url.lock().unwrap_or_else(PoisonError::into_inner) = Some(url.clone());
    }

    /// The URL of the head that has arrived, if one has.
    pub fn url(&self) -> Option<Url> {
        self.url
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl PartialEq for HeadSeen {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

impl Eq for HeadSeen {}

impl std::fmt::Debug for HeadSeen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeadSeen")
            .field("url", &self.url())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_redirect_and_an_empty_status_are_not_a_head() {
        let seen = HeadSeen::default();
        let url = Url::parse("http://example.com/a").unwrap();
        let mut redirect = Headers::new();
        redirect.append("Location", "/b");
        seen.note(&url, 302, &redirect);
        seen.note(&url, 204, &Headers::new());
        seen.note(&url, 205, &Headers::new());
        assert_eq!(seen.url(), None);
        // A 3xx without `Location` is a document.
        seen.note(&url, 300, &Headers::new());
        assert_eq!(seen.url(), Some(url));
    }
}
