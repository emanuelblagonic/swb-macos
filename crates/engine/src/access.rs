//! How a document asks for a resource that may be of another origin: the mode and
//! the credentials of the request ([`Access`]), and the key of the document's
//! images, which holds them next to the URL ([`ImageKey`], ADR 0076).
//!
//! Security: whether a page may read the pixels of an image depends on the
//! request that brought it, not on its URL. An image that came without CORS and
//! one that came with it are two entries everywhere, as in HTML's "list of
//! available images" (its key: URL, CORS mode, origin; a document has one
//! origin), so the one never lends the other its origin-clean flag.
//! <https://html.spec.whatwg.org/multipage/images.html#list-of-available-images>

use std::fmt;

use swb_dom::ElementData;
use swb_net::{CredentialsMode, Request, RequestMode, Url};

/// The mode and the credentials of a request, which decide whether it can take
/// the response of another one (measured: they must be the same, also in the
/// mode `no-cors`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Access {
    pub(crate) cors: bool,
    credentials: CredentialsMode,
}

impl Access {
    /// Of the requests of elements without `crossorigin`, and of CSS images.
    pub(crate) const NO_CORS: Access = Access {
        cors: false,
        credentials: CredentialsMode::Include,
    };
    /// Of web fonts and of `crossorigin=anonymous`.
    pub(crate) const ANONYMOUS: Access = Access {
        cors: true,
        credentials: CredentialsMode::SameOrigin,
    };

    /// What the `crossorigin` attribute of `element` says; an unknown value is
    /// `anonymous`.
    /// <https://html.spec.whatwg.org/multipage/urls-and-fetching.html#cors-settings-attributes>
    pub(crate) fn of_element(element: &ElementData) -> Access {
        match element.attr("crossorigin") {
            None => Access::NO_CORS,
            Some(v) if v.eq_ignore_ascii_case("use-credentials") => Access {
                cors: true,
                credentials: CredentialsMode::Include,
            },
            Some(_) => Access::ANONYMOUS,
        }
    }

    /// Of `request`; `None` for a mode that shares nothing.
    pub(crate) fn of_request(request: &Request) -> Option<Access> {
        let cors = match request.mode {
            RequestMode::NoCors => false,
            RequestMode::Cors => true,
            _ => return None,
        };
        Some(Access {
            cors,
            credentials: request.credentials,
        })
    }

    /// Gives `request` this mode and these credentials.
    pub(crate) fn apply(self, request: &mut Request) {
        request.mode = if self.cors {
            RequestMode::Cors
        } else {
            RequestMode::NoCors
        };
        request.credentials = self.credentials;
    }
}

/// An image of a document: its URL and how the document asked for it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ImageKey {
    pub(crate) url: Url,
    pub(crate) access: Access,
}

impl ImageKey {
    /// The image at `url` of a request without CORS: of an element without
    /// `crossorigin` and of CSS.
    pub(crate) fn no_cors(url: Url) -> ImageKey {
        ImageKey {
            url,
            access: Access::NO_CORS,
        }
    }
}

impl fmt::Display for ImageKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.url.fmt(f)
    }
}
