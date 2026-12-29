//! Resource loading: `http`, `https`, `file`, `data`, `blob` and `about` URLs,
//! cookies, and replay from fixtures.
//!
//! The central abstraction is the [`Fetcher`] trait: one request, one
//! response, no redirects. Implementations:
//!
//! - [`NetworkFetcher`]: the real network (HTTP and HTTPS through `ureq`
//!   and `rustls`), local files, `data:`, `about:blank` and `blob:` (`builtin.rs`; a
//!   `Request::blob` carries the bytes).
//! - [`ReplayFetcher`]: answers requests from a fixture directory. Tests
//!   use it, so that they never access the network.
//! - [`RecordingFetcher`]: wraps another fetcher and stores every response
//!   in a fixture directory.
//! - [`ExtendingFetcher`]: answers from a fixture directory and fetches and
//!   records only the requests that it does not have.
//!
//! [`fetch_following_redirects`] follows redirects on top of any fetcher.
//! [`Loader`] runs fetches on worker threads and returns the results through
//! a channel.
//!
//! [`Loader::open_media`] opens a media file for a demux thread: blocking
//! reads and seeks over `Range` requests (or a file, or bytes), with a block
//! cache, read-ahead, a byte budget and cancellation (see [`media`]).
//!
//! The `Referer` header and the referrer policies are in `referrer.rs`, the `Sec-Fetch-*`
//! headers in `fetch_metadata.rs`, and what a page may know of the timing of an exchange
//! (Resource Timing) in `timing.rs`.
//!
//! [`CookieJar`] stores cookies. Each [`NetworkFetcher`] has one jar for
//! all its HTTP requests (see ADR 0012).
//!
//! [`Loader::open_socket`] opens a WebSocket connection ([`Socket`]).
//!
//! The fixture directory format is documented in [`fixture`].

mod budget;
mod builtin;
mod cache;
mod cookies;
mod cors;
mod cors_fetch;
mod data_url;
mod download;
mod error;
mod escape;
mod fetch;
mod fetch_metadata;
mod file_types;
pub mod fixture;
mod head_seen;
mod headers;
mod incoming;
mod integrity;
mod loader;
pub mod media;
mod mime;
mod network;
mod range;
mod referrer;
mod request;
mod response;
mod route;
mod site;
mod slow;
#[cfg(any(test, feature = "test-server"))]
pub mod test_server;
#[cfg(test)]
mod test_util;
mod timing;
mod websocket;

pub use budget::{ByteBudget, MediaLease, Reservation};
pub use cache::{HttpCache, Limits as CacheLimits};
pub use cookies::{Cookie, CookieJar, SameSite, TimeSource};
pub use cors::{
    CorsFailure, ResponseKind, console_message, filter_response, is_cors_safelisted_header,
};
pub use data_url::{decode as decode_data_url, percent_decode};
pub use download::{DownloadSlot, file_name, is_attachment};
pub use error::{CorsError, NetError};
pub use escape::escape_html;
pub use fetch::{
    Fetcher, StreamResponse, fetch_following_redirects, fetch_stream_following_redirects,
};
pub use fetch_metadata::SiteDistance;
pub use fixture::{ExtendingFetcher, RecordingFetcher, ReplayFetcher};
pub use head_seen::HeadSeen;
pub use headers::{Headers, is_token};
pub use incoming::{BodyEnd, BodyOutcome, BodyWake, Incoming, Taken};
pub use integrity::Integrity;
pub use loader::{
    API_WORKERS, ClientId, Completion, CompletionSink, KEPT_PREFIX, Loader, LoaderHandle,
    NO_CLIENT, Prepare, Prepared, RequestId, Share, SharedDownload, WAKE_CLIENT,
};
pub use media::{
    MediaHandle, MediaOptions, MediaResource, MediaStats, OwnerNotify, ReadAhead,
    STREAM_WINDOW_SECONDS,
};
pub use network::{NetworkFetcher, USER_AGENT};
pub use referrer::{
    ReferrerPolicy, ReferrerSource, Sent, SentReferrer, referrer_for, referrer_origin,
    without_credentials,
};
pub use request::{
    BlobBody, CacheMode, CredentialsMode, Destination, Method, RedirectMode, Request, RequestMode,
    Tainting,
};
pub use response::{ContentType, Response};
pub use route::{ReplayRoute, RouteError, RouteFetcher};
pub use site::{
    is_downgrade, is_potentially_trustworthy, is_top_level_domain, same_site, site_text,
};
pub use slow::{Claim, Late, SlowFetcher, SlowRule, SlowRuleError, SlowRules};
pub use timing::{BodyInfo, CacheUse, ServerTiming, Timing, TimingDetails};
pub use url::{Origin, Url};
pub use websocket::{Socket, SocketDialer, SocketEnd, SocketEvent, SocketMessage, SocketRequest};
