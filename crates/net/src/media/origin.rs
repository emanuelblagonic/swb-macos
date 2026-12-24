//! The origins of the responses of a media resource (ADR 0181 section 1).
//!
//! A media resource is read with many `Range` requests, and each of them
//! can be redirected on its own. A page must not read bytes of another
//! origin that came in a response without CORS, and it must not learn about
//! them by the way that they decode next to bytes of its own (a header of
//! the page's server, the body of another site's file). So each response is
//! checked when it arrives, before a byte of it reaches the cache:
//!
//! - HTML "verify a media response": the resource has an origin, that of
//!   its responses. A response of another origin than the earlier ones is
//!   refused when the page may not read it (it is CORS-cross-origin); when
//!   the page may read it, the origin of the resource becomes "multiple".
//! - Whether the page may read every response is kept as a fact that never
//!   goes back ([`Origins::cors_same_origin`]): the frames of a resource
//!   with one response that the page may not read are not origin-clean,
//!   whatever the URL of the first or of the last response is.
//!
//! Deliberately stricter than the standard in two places: a response with
//! the status 200 (a server that ignores `Range`) records its origin as a
//! 206 does (the standard looks only at 206 responses), and a response that
//! was refused makes the resource unreadable for the page from then on.
//!
//! <https://html.spec.whatwg.org/multipage/media.html#verify-a-media-response>

use url::{Origin, Url};

use crate::cors::ResponseKind;
use crate::error::NetError;

/// HTML: the origin of a media resource. (`"rewritten"` is for service
/// workers, which swb does not have.)
#[derive(Debug, Default, PartialEq)]
enum ResourceOrigin {
    /// No response yet.
    #[default]
    None,
    /// Every response had this origin.
    One(Origin),
    /// Responses of several origins, each readable by the page.
    Multiple,
}

/// What the responses of a resource said about its origin.
#[derive(Debug, Default)]
pub(crate) struct Origins {
    origin: ResourceOrigin,
    /// A response was not readable by the page, or one was refused.
    tainted: bool,
}

impl Origins {
    /// Checks a response of the kind `kind` from `url` (the URL after the
    /// redirects) to a request of the document with the origin `initiator`
    /// (`None`: no document, the browser itself). An error refuses the
    /// response: its body must not be read.
    pub(crate) fn admit(
        &mut self,
        initiator: Option<&Origin>,
        kind: ResponseKind,
        url: &Url,
    ) -> Result<(), NetError> {
        let origin = url.origin();
        let readable = readable(initiator, kind, &origin);
        if !readable {
            self.tainted = true;
        }
        let same = match &self.origin {
            ResourceOrigin::None => true,
            ResourceOrigin::One(previous) => *previous == origin,
            ResourceOrigin::Multiple => false,
        };
        if same {
            self.origin = ResourceOrigin::One(origin);
            return Ok(());
        }
        if !readable {
            return Err(NetError::Blocked(format!(
                "media {url}: the response has another origin than the earlier responses of the resource, and the page may not read it"
            )));
        }
        self.origin = ResourceOrigin::Multiple;
        Ok(())
    }

    /// HTML "CORS-same-origin": the page may read every response that the
    /// resource got. False from the first response that it may not read, or
    /// that was refused, and for ever.
    pub(crate) fn cors_same_origin(&self) -> bool {
        !self.tainted
    }
}

/// Whether the document of origin `initiator` may read a response of the
/// kind `kind` whose URL has the origin `origin`. Fetch gives the kind
/// `Basic` only to a response of the document's origin; the comparison here
/// repeats that, so that this check does not depend on it.
fn readable(initiator: Option<&Origin>, kind: ResponseKind, origin: &Origin) -> bool {
    match kind {
        ResponseKind::Cors => true,
        ResponseKind::Basic => initiator.is_none_or(|document| document == origin),
        ResponseKind::Opaque | ResponseKind::OpaqueRedirect => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{Origins, ResponseKind};
    use url::{Origin, Url};

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    fn page() -> Origin {
        url("https://page.test/").origin()
    }

    #[test]
    fn responses_of_the_page_are_readable_and_stay_one_origin() {
        let mut origins = Origins::default();
        assert!(origins.cors_same_origin());
        for path in ["a", "b"] {
            let from = url(&format!("https://page.test/{path}"));
            assert!(
                origins
                    .admit(Some(&page()), ResponseKind::Basic, &from)
                    .is_ok()
            );
        }
        assert!(origins.cors_same_origin());
    }

    #[test]
    fn an_opaque_response_of_another_origin_is_refused_after_one_of_the_page() {
        let mut origins = Origins::default();
        let own = url("https://page.test/v");
        let other = url("https://other.test/v");
        assert!(
            origins
                .admit(Some(&page()), ResponseKind::Basic, &own)
                .is_ok()
        );
        assert!(
            origins
                .admit(Some(&page()), ResponseKind::Opaque, &other)
                .is_err()
        );
        // The refusal stays, also when the next response is the page's.
        assert!(!origins.cors_same_origin());
        assert!(
            origins
                .admit(Some(&page()), ResponseKind::Basic, &own)
                .is_ok()
        );
        assert!(!origins.cors_same_origin());
    }

    #[test]
    fn an_opaque_resource_takes_no_response_of_another_origin() {
        let mut origins = Origins::default();
        let other = url("https://other.test/v");
        assert!(
            origins
                .admit(Some(&page()), ResponseKind::Opaque, &other)
                .is_ok()
        );
        assert!(!origins.cors_same_origin());
        // More of the same origin is allowed (and not readable).
        assert!(
            origins
                .admit(Some(&page()), ResponseKind::Opaque, &other)
                .is_ok()
        );
        // A redirect back to the page's origin keeps the opaque tainting.
        let back = url("https://page.test/v");
        assert!(
            origins
                .admit(Some(&page()), ResponseKind::Opaque, &back)
                .is_err()
        );
        let third = url("https://third.test/v");
        assert!(
            origins
                .admit(Some(&page()), ResponseKind::Opaque, &third)
                .is_err()
        );
        assert!(!origins.cors_same_origin());
    }

    #[test]
    fn responses_that_passed_the_cors_check_may_mix_origins() {
        let mut origins = Origins::default();
        for host in ["a.test", "b.test", "a.test"] {
            let from = url(&format!("https://{host}/v"));
            assert!(
                origins
                    .admit(Some(&page()), ResponseKind::Cors, &from)
                    .is_ok()
            );
        }
        assert!(origins.cors_same_origin());
        // After "multiple" an opaque response of any origin is refused.
        let own = url("https://a.test/v");
        assert!(
            origins
                .admit(Some(&page()), ResponseKind::Opaque, &own)
                .is_err()
        );
        assert!(!origins.cors_same_origin());
    }

    #[test]
    fn a_basic_response_of_another_origin_is_not_readable() {
        // Fetch does not make one; the check does not depend on that.
        let mut origins = Origins::default();
        let other = url("https://other.test/v");
        assert!(
            origins
                .admit(Some(&page()), ResponseKind::Basic, &other)
                .is_ok()
        );
        assert!(!origins.cors_same_origin());
        // Without a document (the browser itself) nothing is to protect.
        let mut origins = Origins::default();
        assert!(origins.admit(None, ResponseKind::Basic, &other).is_ok());
        assert!(origins.cors_same_origin());
    }
}
