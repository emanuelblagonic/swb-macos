//! The `blob:` URLs that a document loads for itself: images, scripts, modules, style
//! sheets and fonts (File API "Resolution of blob URLs",
//! <https://w3c.github.io/FileAPI/#blob-url-resolve>).
//!
//! The Blob URL store belongs to the script runtime of the document's agent
//! ([`swb_web::BlobUrlStore`]), so a document finds the URLs of its own origin only. A frame
//! document gets the store when it is made, as its first loads start then, also if it never
//! runs a script; another document gets it with its first task. The request takes the content along
//! ([`swb_net::Request::blob`]): a script can revoke the URL after the load has started.
//! That is when the element's fetch starts, which for a script or a module is at once, and
//! for an image or a style sheet at the end of the task. Chromium 148 takes the content of an
//! image in the microtask after `src` is set, and that of a style sheet at once (measured,
//! cases `img-revoke` and `sheet-revoke`; `DEPARTURES` of `blob_sync_probe.rs`, row
//! `img-revoke`: swb takes the image at the end of the task, after the microtasks).
//!
//! The bytes of the requests that are on their way count in a budget of [`MAX_BLOB_BODIES`]:
//! one for the top-level document and one for all frame documents. Without it a page could
//! start any number of requests of one large blob.
//!
//! Navigations (`iframe`, a link) to a `blob:` URL are not here: they are refused.

use std::sync::Arc;

use swb_net::{ByteBudget, Destination, Request, Reservation, Url};
use swb_web::BlobUrlStore;

use super::DocumentState;

/// The most bytes of blobs in requests that are on their way. The number is the same as
/// `swb_web`'s `MAX_BLOB_URL_BYTES` (what the Blob URL stores keep alive), but the two
/// bounds are independent: this one counts the copies that requests carry, which a
/// revoked URL does not free.
const MAX_BLOB_BODIES: usize = 256 << 20;

/// The Blob URLs of a document.
#[derive(Clone, Debug)]
pub(crate) struct Blobs {
    /// `None` until a script runtime has the document.
    pub(crate) urls: Option<BlobUrlStore>,
    pub(crate) budget: Arc<ByteBudget>,
}

impl Default for Blobs {
    fn default() -> Blobs {
        Blobs {
            urls: None,
            budget: ByteBudget::new(MAX_BLOB_BODIES),
        }
    }
}

impl DocumentState {
    /// See `swb_web::EngineHost::use_blob_urls`. The agent of a document does not change.
    pub(crate) fn use_blob_urls(&mut self, urls: &BlobUrlStore) {
        if self.blobs.urls.is_none() {
            self.blobs.urls = Some(urls.clone());
        }
    }

    /// [`DocumentState::may_load`] for a resource of the document, which can also be a
    /// `blob:` URL. If the URL names nothing, the request fails.
    pub(crate) fn may_load_resource(&self, url: &Url) -> bool {
        self.may_load(url) || url.scheme() == "blob"
    }

    /// Gives a request of a `blob:` URL its content, with the room for it. Without room it
    /// fails as if the URL named nothing.
    pub(crate) fn attach_blob(&self, request: &mut Request) {
        if request.url.scheme() != "blob" || request.blob.is_some() {
            return;
        }
        let Some(urls) = &self.blobs.urls else {
            return;
        };
        let mut reservation = None;
        // A style sheet is fetched when its element is inserted: its URL can have gone since.
        let revoked = request.destination == Destination::Style;
        let body = urls.body(request.url.as_str(), revoked, |len| {
            reservation = usize::try_from(len)
                .ok()
                .and_then(|len| Reservation::new(&self.blobs.budget, len));
            if reservation.is_none() {
                log::warn!("a document loads too many bytes of blobs at once");
            }
            reservation.is_some()
        });
        if let Some(body) = body {
            request.blob = Some(Arc::new(body));
            request.reservation = reservation;
        }
    }
}
