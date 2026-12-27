//! The scripts of a classic worker: its own (HTML "fetch a classic worker script",
//! <https://html.spec.whatwg.org/multipage/webappapis.html#fetch-a-classic-worker-script>) and
//! those of `importScripts()` ("fetch a classic worker-imported script").
//!
//! - *Requests.* The worker's own script has the mode `same-origin`, so a redirect to another
//!   origin is a network error. An imported script has the mode `no-cors`: it can come from any
//!   origin. The thread waits for both ([`Network::fetch_and_wait`]).
//! - *Types.* An imported script from the network needs a JavaScript type (measured, case
//!   `import-scripts-responses` of `tools/probes/workers-network.json`). The worker's own script
//!   has the rule of a page's classic scripts: `image/*`, `audio/*`, `video/*`, `text/csv` and
//!   a type that is not JavaScript under `nosniff` fail, and other types run, as in Chromium
//!   (measured, case `script-responses` of `tools/probes/workers-thread.json`; HTML asks for a
//!   JavaScript type). `blob:` and `data:` URLs may have any type (measured).
//! - *Encoding.* A byte order mark, else the charset of the type (of the response, the Blob
//!   or the `data:` URL), else UTF-8 (measured, the cases `script-responses`,
//!   `blob-url-workers`, `data-url-workers` and `import-scripts-responses`; HTML says UTF-8
//!   always).
//! - *Memory.* The copy of the bytes and the decoded text count in the share of the heaps
//!   ([`Held`]) until the script ran: 128 workers of one Blob of 64 MiB would hold 16 GiB
//!   else. A script that does not fit fails.

use swb_net::{
    ContentType, CredentialsMode, Destination, NetError, Origin, Request, RequestMode, Response,
    Url,
};
use swb_web::{FetchedScript, PageClock, WorkerScript};

use super::network::{Network, Waited};
use super::{Held, WorkerOrigin};
use crate::document::{decode_script, script_type_is_refused};

/// Which script of a worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// The script that the worker runs.
    Own,
    /// The root of a module worker, fetched with the credentials of the constructor.
    OwnModule(CredentialsMode),
    /// A script of `importScripts()`.
    Imported,
}

/// A script, and the URL of its response.
pub(super) struct Script {
    pub(super) source: String,
    pub(super) url: Url,
    pub(super) timing: Option<Box<swb_net::Timing>>,
    /// What its text counts. Dropped with it.
    pub(super) held: Held,
    /// The policy of its `Referrer-Policy` header, if it has one: the policy of the worker.
    pub(super) policy: Option<swb_net::ReferrerPolicy>,
}

/// Why there is no script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoScript {
    /// It did not come, or is no script; the log says why.
    Failed,
    /// The worker was told to end.
    Ended,
}

/// Makes room for the text of a script of `bytes` bytes and a copy of them. The text can be
/// longer than that ([`decode`] corrects it).
fn make_room(held: &mut Held, bytes: usize) -> Result<(), NoScript> {
    if held.set(bytes.saturating_mul(2)) {
        return Ok(());
    }
    log::warn!("the script of a worker failed: the workers of the page hold too much memory");
    Err(NoScript::Failed)
}

/// The text of a script.
fn decode(
    held: &mut Held,
    content_type: Option<&ContentType>,
    body: impl AsRef<[u8]>,
) -> Result<String, NoScript> {
    make_room(held, body.as_ref().len())?;
    let charset = content_type.and_then(|c| c.charset.as_deref());
    let source = decode_script(body.as_ref(), charset, encoding_rs::UTF_8);
    drop(body);
    if !held.set(source.len()) {
        log::warn!("the script of a worker failed: its text is too long");
        return Err(NoScript::Failed);
    }
    Ok(source)
}

/// Gets the script at `url`, on the thread of the worker, which waits for the network. `from` is
/// the worker for an imported script, and its owner for the worker's own one.
pub(super) fn load(
    kind: Kind,
    url: Url,
    script: &WorkerScript,
    from: &WorkerOrigin,
    network: &mut Network,
    clock: &PageClock,
    mut held: Held,
) -> Result<Script, NoScript> {
    let module = matches!(kind, Kind::OwnModule(_));
    if let Some(source) = local_text(&url, script, module, &mut held)? {
        return Ok(Script {
            source,
            url,
            held,
            policy: None,
            timing: None,
        });
    }
    let (response, timing) = fetch(kind, &url, from, network, clock)?;
    let content_type = response.content_type();
    let policy = swb_net::ReferrerPolicy::of_response(&response.headers);
    let source = decode(&mut held, content_type.as_ref(), response.body)?;
    Ok(Script {
        source,
        url: response.url,
        timing,
        held,
        policy,
    })
}

/// The response of a script from the network.
fn fetch(
    kind: Kind,
    url: &Url,
    from: &WorkerOrigin,
    network: &mut Network,
    clock: &PageClock,
) -> Result<(Response, Option<Box<swb_net::Timing>>), NoScript> {
    if !matches!(url.scheme(), "http" | "https") {
        log::warn!("the script {url} of a worker failed: not a URL of a script");
        return Err(NoScript::Failed);
    }
    let mut request = match kind {
        Kind::Own | Kind::OwnModule(_) => {
            let mut request = Request::get(url.clone(), Destination::Worker);
            // The root of a module worker has the mode `same-origin` too (measured: no
            // `Origin` header); its credentials are those of the constructor.
            request.mode = RequestMode::SameOrigin;
            request.credentials = match kind {
                Kind::OwnModule(credentials) => credentials,
                _ => CredentialsMode::SameOrigin,
            };
            request
        }
        Kind::Imported => Request::get(url.clone(), Destination::Script),
    };
    from.sign(&mut request);
    let (response, timing) = match network.fetch_and_wait(clock, request, None) {
        Waited::Answer(completion) => (completion.result, completion.timing),
        Waited::Ended => return Err(NoScript::Ended),
        Waited::Refused | Waited::TimedOut => return Err(NoScript::Failed),
    };
    let response = match response {
        Ok(response) => response,
        Err(error) => {
            log::warn!("the script {url} of a worker failed: {error}");
            return Err(NoScript::Failed);
        }
    };
    if !response.is_success() {
        log::warn!(
            "the script {} of a worker failed: HTTP {}",
            response.url,
            response.status
        );
        return Err(NoScript::Failed);
    }
    if script_type_is_refused(
        &response,
        matches!(kind, Kind::Imported | Kind::OwnModule(_)),
    ) {
        return Err(NoScript::Failed);
    }
    Ok((response, timing))
}

/// True for a script whose errors other scripts may not see (HTML "muted errors"): it came from
/// another origin, without CORS.
pub(super) fn has_muted_errors(url: &Url, origin: &Origin) -> bool {
    matches!(url.scheme(), "http" | "https") && url.origin() != *origin
}

/// The text of a module that the network answered: `None` if the response is no module (an
/// error, an error status, a type that is not JavaScript: all are fetch errors). `held` counts
/// the text until the caller drops it.
pub(super) fn module_of(
    result: Result<Response, NetError>,
    held: &mut Held,
) -> Option<FetchedScript> {
    let response = match result {
        Ok(response) => response,
        Err(error) => {
            log::warn!("a module of a worker failed: {error}");
            return None;
        }
    };
    if !response.is_success() {
        log::warn!(
            "the module {} of a worker failed: HTTP {}",
            response.url,
            response.status
        );
        return None;
    }
    if script_type_is_refused(&response, true) {
        return None;
    }
    let content_type = response.content_type();
    let source = decode(held, content_type.as_ref(), response.body).ok()?;
    Some(FetchedScript {
        source,
        url: response.url.to_string(),
    })
}

/// True if a module of `content_type` may run: a JavaScript MIME type, for Blob and `data:`
/// URLs too (HTML "fetch a single module script"; measured: a Blob or `data:` URL of
/// `text/plain` or of no type fails as a root and as an import, while a classic worker runs any
/// type).
fn is_module_type(url: &Url, content_type: Option<&ContentType>) -> bool {
    let essence = content_type.map_or("", |c| c.essence.as_str());
    let javascript = swb_web::is_javascript_mime_type(essence);
    if !javascript {
        log::warn!(
            "the module {} of a worker failed: its MIME type ('{essence}') is not JavaScript",
            super::log_url(url.as_str())
        );
    }
    javascript
}

/// The text of a script at a `blob:` or `data:` URL, which needs no network: `None` for a URL of
/// another kind. A module must have a JavaScript type ([`is_module_type`]).
fn local_text(
    url: &Url,
    script: &WorkerScript,
    module: bool,
    held: &mut Held,
) -> Result<Option<String>, NoScript> {
    match script {
        WorkerScript::Blob(blob) => {
            let blob = blob.as_ref().ok_or(NoScript::Failed)?;
            make_room(held, blob.len())?;
            let content_type = ContentType::parse(blob.content_type());
            if module && !is_module_type(url, content_type.as_ref()) {
                return Err(NoScript::Failed);
            }
            Ok(Some(decode(held, content_type.as_ref(), blob.to_vec())?))
        }
        WorkerScript::Url if url.scheme() == "data" => {
            make_room(held, url.as_str().len())?;
            let Some((content_type, body)) = swb_net::decode_data_url(url) else {
                log::warn!("the script of a worker failed: the data: URL is not valid");
                return Err(NoScript::Failed);
            };
            if module && !is_module_type(url, Some(&content_type)) {
                return Err(NoScript::Failed);
            }
            Ok(Some(decode(held, Some(&content_type), body)?))
        }
        WorkerScript::Url => Ok(None),
    }
}

/// The text of a module at a `blob:` or `data:` URL, which needs no network. Its type must be
/// JavaScript ([`is_module_type`]).
pub(super) fn local_module(
    url: &Url,
    script: &WorkerScript,
    held: &mut Held,
) -> Option<FetchedScript> {
    let source = local_text(url, script, true, held).ok()??;
    Some(FetchedScript {
        source,
        url: url.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::workers::WorkerPool;

    fn held() -> Held {
        Held::new(&Arc::new(WorkerPool::new(Arc::new(|| {}))))
    }

    fn response(status: u16, kind: &str, body: &[u8]) -> Response {
        Response {
            url: Url::parse("http://a.test/m.js").unwrap(),
            status,
            headers: [("content-type", kind)].into_iter().collect(),
            body: body.to_vec(),
            redirected: false,
        }
    }

    /// A module needs a success status and a JavaScript type; the text has the charset of
    /// the type.
    #[test]
    fn a_module_from_the_network_needs_a_type_and_a_status() {
        let mut held = held();
        let ok = module_of(
            Ok(response(200, "text/javascript", b"export {}")),
            &mut held,
        )
        .unwrap();
        assert_eq!(
            (ok.source.as_str(), ok.url.as_str()),
            ("export {}", "http://a.test/m.js")
        );
        assert!(module_of(Ok(response(200, "text/plain", b"export {}")), &mut held).is_none());
        assert!(module_of(Ok(response(404, "text/javascript", b"x")), &mut held).is_none());
        assert!(module_of(Err(NetError::Aborted), &mut held).is_none());
        let latin = module_of(
            Ok(response(
                200,
                "text/javascript; charset=iso-8859-1",
                b"'\xe9'",
            )),
            &mut held,
        );
        assert_eq!(latin.unwrap().source, "'é'");
    }

    /// Blob and `data:` modules come without a request, with a JavaScript type; another type, a
    /// Blob URL that is not there, and another scheme give no text.
    #[test]
    fn local_modules_need_a_javascript_type() {
        let mut held = held();
        let data = Url::parse("data:text/javascript,export%20default%201").unwrap();
        let module = local_module(&data, &WorkerScript::Url, &mut held).unwrap();
        assert_eq!(module.source, "export default 1");
        for other in [
            "data:text/plain,export%20default%201",
            "data:,export%20default%201",
        ] {
            let other = Url::parse(other).unwrap();
            assert!(local_module(&other, &WorkerScript::Url, &mut held).is_none());
        }
        assert!(local_module(&data, &WorkerScript::Blob(None), &mut held).is_none());
        let http = Url::parse("http://a.test/m.js").unwrap();
        assert!(local_module(&http, &WorkerScript::Url, &mut held).is_none());
    }
}
