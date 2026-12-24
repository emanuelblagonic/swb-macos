//! The `blob:` URLs that a document loads for itself: images, scripts, modules, style
//! sheets and fonts (File API "Resolution of blob URLs",
//! <https://w3c.github.io/FileAPI/#blob-url-resolve>).
//!
//! The Blob URL store belongs to the script runtime of the document's agent
//! ([`swb_web::BlobUrlStore`]), so a document finds the URLs of its own origin only, and a
//! document that no script runtime had finds none. The request takes the content along
//! ([`swb_net::Request::blob`]): a script can revoke the URL after the load has started.
//! That is when the element's fetch starts, which for a script or a module is at once, and
//! for an image or a style sheet at the end of the task. Chrome 159 takes the content of an
//! image at that time too (an image whose URL the same task revokes fires `error`), but
//! that of a style sheet at once.
//!
//! The bytes of the requests that are on their way count in a budget: the page's for the
//! bodies of frame documents, or one of [`MAX_BLOB_BODIES`] for the top-level document.
//! Without it a page could start any number of requests of one large blob.
//!
//! Navigations (`iframe`, a link) to a `blob:` URL are not here: they are refused.

use std::sync::Arc;

use swb_net::{ByteBudget, Request, Reservation, Url};
use swb_web::BlobUrlStore;

use super::DocumentState;

/// The most bytes of blobs in the requests of the top-level document: what the Blob URL
/// store of a page can hold.
const MAX_BLOB_BODIES: usize = 256 << 20;

/// The Blob URLs of a document.
#[derive(Debug)]
pub(crate) struct Blobs {
    urls: BlobUrlStore,
    budget: Arc<ByteBudget>,
}

impl DocumentState {
    /// See `swb_web::EngineHost::use_blob_urls`. The agent of a document does not change.
    pub(crate) fn use_blob_urls(&mut self, urls: &BlobUrlStore) {
        if self.blobs.is_none() {
            let budget = self
                .body_budget
                .clone()
                .unwrap_or_else(|| ByteBudget::new(MAX_BLOB_BODIES));
            self.blobs = Some(Blobs {
                urls: urls.clone(),
                budget,
            });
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
        let Some(blobs) = &self.blobs else {
            return;
        };
        let mut reservation = None;
        let body = blobs.urls.body(request.url.as_str(), |len| {
            reservation = usize::try_from(len)
                .ok()
                .and_then(|len| Reservation::new(&blobs.budget, len));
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
