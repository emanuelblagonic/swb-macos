//! Files to save: navigations whose response is no document, and links with a
//! `download` attribute.
//!
//! A front end that saves files turns this on ([`Page::set_takes_downloads`]) and
//! takes them ([`Page::take_downloads`]) after its calls into the page. Without it a
//! page cannot save anything: a file is an error page, and a link with `download`
//! navigates.
//!
//! What becomes a file:
//!
//! - the response of a navigation (of the page or of a frame) that says
//!   `Content-Disposition: attachment`, or that has a type that swb cannot show. The
//!   document stays, as HTML says ("navigate", the hand-off to the download manager).
//!   For this the document keeps loading while a navigation is pending;
//! - a link with `download` to the same origin, a `data:` or a `blob:` URL (HTML
//!   "download the hyperlink",
//!   <https://html.spec.whatwg.org/multipage/links.html#downloading-hyperlinks>).
//!   For another origin the attribute means nothing (Fetch leaves this to the
//!   browser), and the link navigates.
//!
//! The body does not go through the page: the front end reads it from the open
//! connection ([`Download::open`]). A page gets at most [`MAX_DOWNLOADS`] files
//! without a new click of the user, and a sandboxed frame none without
//! `allow-downloads`.

use std::io::Read;
use std::sync::Arc;

use swb_net::{
    Destination, DownloadSlot, Fetcher, NetError, Request, Response, StreamResponse, Url,
};

use super::loading::Parsed;
use super::{LoadState, Page};
use crate::document::{LinkDownload, MAX_DOWNLOADS};
use crate::frames::FrameId;

/// Where the bytes of a download come from.
enum Source {
    /// The open response of a navigation, or bytes in memory.
    Open(StreamResponse),
    /// A request that [`Download::open`] sends.
    Request(Box<Request>, Arc<dyn Fetcher>),
}

/// A file that the page wants to save.
pub struct Download {
    /// The URL of the file.
    pub url: Url,
    /// The name that the link asks for.
    wanted: Option<String>,
    source: Source,
}

/// A download whose bytes arrive ([`Download::open`]).
pub struct OpenDownload {
    /// The name for the file: safe in a folder ([`swb_net::file_name`]).
    pub name: String,
    /// The size in bytes, if the server said it.
    pub size: Option<u64>,
    /// The content.
    pub body: Box<dyn Read + Send>,
}

impl std::fmt::Debug for Download {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Download")
            .field("url", &self.url.as_str())
            .field("wanted", &self.wanted)
            .finish_non_exhaustive()
    }
}

impl Download {
    /// Sends the request if it is not sent yet, and returns the content. It waits for
    /// the network, so call it on a thread of its own.
    pub fn open(self) -> Result<OpenDownload, NetError> {
        let streamed = match self.source {
            Source::Open(streamed) => streamed,
            Source::Request(request, fetcher) => {
                swb_net::fetch_stream_following_redirects(&*fetcher, *request)?
            }
        };
        let head = &streamed.head;
        if !head.is_success() {
            return Err(NetError::Http(format!("HTTP status {}", head.status)));
        }
        let mut name = swb_net::file_name(head, self.wanted.as_deref());
        if !name.contains('.')
            && let Some(ending) = head.content_type().and_then(|t| ending(&t.essence))
        {
            name = format!("{name}.{ending}");
        }
        // The size of a compressed body is not the size of the file.
        let size = head
            .headers
            .get("content-length")
            .filter(|_| head.headers.get("content-encoding").is_none())
            .and_then(|length| length.trim().parse().ok());
        Ok(OpenDownload {
            name,
            size,
            body: streamed.body,
        })
    }
}

/// The downloads of a page.
#[derive(Debug, Default)]
pub(super) struct Downloads {
    enabled: bool,
    ready: Vec<Download>,
    /// The files since the last click of the user.
    since_click: usize,
    /// The state and the error of the document while a navigation is pending
    /// ([`Page::end_without_document`]).
    document: Option<(LoadState, Option<String>)>,
}

impl Downloads {
    pub(super) fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// A navigation starts, and the document goes on meanwhile.
    pub(super) fn note_document(&mut self, state: LoadState, error: Option<String>) {
        self.document = Some((state, error));
    }

    /// What [`Downloads::note_document`] kept.
    pub(super) fn take_document(&mut self) -> Option<(LoadState, Option<String>)> {
        self.document.take()
    }

    /// True for the types that become a document with their text. A front end
    /// without downloads shows fewer, and an error for the others.
    pub(super) fn shows_as_text(&self, essence: &str) -> bool {
        if self.enabled {
            is_text(essence)
        } else {
            essence.starts_with("text/") || essence == "application/json"
        }
    }

    /// The slot for the request of a new navigation.
    pub(super) fn slot(&self) -> Option<Arc<DownloadSlot>> {
        self.enabled
            .then(|| Arc::new(DownloadSlot::new(leaves_the_page)))
    }

    /// True if `response` is a file to save.
    pub(super) fn takes(&self, response: &Response) -> bool {
        self.enabled && is_file(response)
    }

    pub(super) fn user_clicked(&mut self) {
        self.since_click = 0;
    }

    fn add(&mut self, download: Download) {
        if self.since_click >= MAX_DOWNLOADS {
            log::warn!(
                "too many files without a click: not saving {}",
                download.url
            );
            return;
        }
        self.since_click += 1;
        self.ready.push(download);
    }
}

impl Page {
    /// Says whether the front end saves files. Off by default.
    pub fn set_takes_downloads(&mut self, enabled: bool) {
        self.downloads.enabled = enabled;
    }

    /// The files that the page asked to save since the last call.
    pub fn take_downloads(&mut self) -> Vec<Download> {
        std::mem::take(&mut self.downloads.ready)
    }

    /// Ends the pending navigation without a new document: the old one is as if
    /// nothing happened, and what it loads goes on.
    pub(super) fn end_without_document(&mut self) {
        self.document_request = None;
        self.pending = None;
        self.url = self.doc.as_ref().map(|d| d.url().clone());
        (self.state, self.error) = match self.downloads.document.take() {
            Some(before) if self.doc.is_some() => before,
            _ => (LoadState::Idle, None),
        };
    }

    /// The pending navigation saves no file: its source may not.
    pub(super) fn forbid_file(&mut self) {
        if let Some(pending) = &mut self.pending {
            pending.no_file = true;
        }
    }

    /// Keeps the response of a navigation as a file. The open body is in `slot`;
    /// without one (a replay, a `data:` URL) `response` has the body.
    pub(super) fn keep_response(&mut self, slot: Option<Arc<DownloadSlot>>, response: Response) {
        let url = response.url.clone();
        let open = slot.and_then(|slot| slot.take());
        self.downloads.add(Download {
            url,
            wanted: None,
            source: Source::Open(open.unwrap_or_else(|| StreamResponse::buffered(response))),
        });
    }

    /// Saves the file of a link with `download` in the document of `source`. Gives the
    /// link back if it navigates instead.
    pub(super) fn save_link(
        &mut self,
        source: FrameId,
        link: LinkDownload,
    ) -> Option<LinkDownload> {
        if !self.downloads.enabled {
            return Some(link);
        }
        let initiator = self.initiator_of(source);
        let own = initiator
            .as_ref()
            .is_some_and(|i| i.origin == link.url.origin());
        let local = matches!(link.url.scheme(), "data" | "blob");
        if !own && !local {
            return Some(link);
        }
        if !self.sandbox_of(source).downloads_allowed() {
            log::info!("{source}: not saving a file from the sandbox");
            return None;
        }
        let from = match link.content {
            Some((body, kind)) => {
                let headers = [("content-type", kind)].into_iter().collect();
                Source::Open(StreamResponse::buffered(Response {
                    url: link.url.clone(),
                    status: 200,
                    headers,
                    body,
                    redirected: false,
                }))
            }
            // The URL of a blob that is gone.
            None if link.url.scheme() == "blob" => return None,
            None => {
                let mut request = Request::get(link.url.clone(), Destination::Document);
                if let Some(initiator) = initiator {
                    let policy = link.target.policy;
                    initiator.with_policy(policy).sign(&mut request);
                }
                Source::Request(Box::new(request), Arc::clone(self.loader.fetcher()))
            }
        };
        self.downloads.add(Download {
            url: link.url,
            wanted: Some(link.name).filter(|name| !name.is_empty()),
            source: from,
        });
        None
    }

    /// The document that plays the sound or video file of `response`, in a front end
    /// that takes downloads: the element loads the file itself, in parts.
    pub(super) fn media_document(&self, response: &Response) -> Option<Parsed> {
        if !self.downloads.enabled || !is_media(response) {
            return None;
        }
        let html = format!(
            "<!DOCTYPE html><style>body{{margin:0;background:#000}}\
             video{{display:block;margin:auto;width:100vw;height:100vh;object-fit:contain}}\
             </style><video controls autoplay src=\"{}\"></video>",
            swb_net::escape_html(response.url.as_str())
        );
        let doc = swb_dom::parse_html_with(&html, self.javascript);
        Some(Parsed::complete(doc, "text/html"))
    }
}

/// True if the body of `response` does not become a document: [`DownloadSlot`].
fn leaves_the_page(response: &Response) -> bool {
    is_file(response) || is_media(response)
}

/// True if a navigation with this response saves a file.
fn is_file(response: &Response) -> bool {
    if !response.is_success() || !matches!(response.url.scheme(), "http" | "https" | "data") {
        return false;
    }
    if swb_net::is_attachment(response) {
        return true;
    }
    response.content_type().is_some_and(|content_type| {
        let essence = content_type.essence.as_str();
        !(is_shown(essence) || is_media(response))
    })
}

/// True for a sound or video file that this build plays.
fn is_media(response: &Response) -> bool {
    cfg!(feature = "media")
        && response.is_success()
        && !swb_net::is_attachment(response)
        && response.content_type().is_some_and(|content_type| {
            matches!(
                content_type.essence.as_str(),
                "video/mp4"
                    | "video/webm"
                    | "video/ogg"
                    | "audio/mpeg"
                    | "audio/mp4"
                    | "audio/aac"
                    | "audio/ogg"
                    | "audio/webm"
                    | "audio/wav"
                    | "audio/x-wav"
                    | "audio/flac"
            )
        })
}

/// True for the types that become a document.
fn is_shown(essence: &str) -> bool {
    let table = matches!(
        essence,
        "text/csv" | "text/calendar" | "text/vcard" | "text/x-vcard" | "text/rtf"
    );
    let picture = matches!(
        essence.strip_prefix("image/"),
        Some(
            "png"
                | "apng"
                | "jpeg"
                | "jpg"
                | "gif"
                | "webp"
                | "avif"
                | "svg+xml"
                | "bmp"
                | "x-icon"
                | "vnd.microsoft.icon"
        )
    );
    essence == "application/xhtml+xml" || picture || (is_text(essence) && !table)
}

/// True for the types whose content is shown as text.
fn is_text(essence: &str) -> bool {
    essence.starts_with("text/")
        || essence.ends_with("+json")
        || (essence.ends_with("+xml") && !essence.starts_with("image/"))
        || matches!(
            essence,
            "application/json"
                | "application/xml"
                | "application/javascript"
                | "application/x-javascript"
        )
}

/// The ending of a file of the type `essence`, for a name without one.
fn ending(essence: &str) -> Option<&'static str> {
    Some(match essence {
        "application/pdf" => "pdf",
        "application/zip" => "zip",
        "application/json" => "json",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "text/plain" => "txt",
        "text/csv" => "csv",
        "text/html" => "html",
        "text/calendar" => "ics",
        "audio/mpeg" => "mp3",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        _ => return None,
    })
}
