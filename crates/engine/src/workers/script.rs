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
    ContentType, CredentialsMode, Destination, Origin, Request, RequestMode, Response, Url,
};
use swb_web::{PageClock, WorkerScript};

use super::network::{Network, Waited};
use super::{Held, WorkerOrigin};
use crate::document::{decode_script, script_type_is_refused};

/// Which script of a worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// The script that the worker runs.
    Own,
    /// A script of `importScripts()`.
    Imported,
}

/// A script, and the URL of its response.
pub(super) struct Script {
    pub(super) source: String,
    pub(super) url: Url,
    /// What its text counts. Dropped with it.
    pub(super) held: Held,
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
    script: WorkerScript,
    from: &WorkerOrigin,
    network: &mut Network,
    clock: &PageClock,
    mut held: Held,
) -> Result<Script, NoScript> {
    let (source, url) = match script {
        WorkerScript::Blob(blob) => {
            let blob = blob.ok_or(NoScript::Failed)?;
            make_room(&mut held, blob.len())?;
            let content_type = ContentType::parse(blob.content_type());
            let source = decode(&mut held, content_type.as_ref(), blob.to_vec())?;
            (source, url)
        }
        WorkerScript::Url if url.scheme() == "data" => {
            make_room(&mut held, url.as_str().len())?;
            let Some((content_type, body)) = swb_net::decode_data_url(&url) else {
                log::warn!("the script of a worker failed: the data: URL is not valid");
                return Err(NoScript::Failed);
            };
            (decode(&mut held, Some(&content_type), body)?, url)
        }
        WorkerScript::Url => {
            let response = fetch(kind, &url, from, network, clock)?;
            let content_type = response.content_type();
            let source = decode(&mut held, content_type.as_ref(), response.body)?;
            (source, response.url)
        }
    };
    Ok(Script { source, url, held })
}

/// The response of a script from the network.
fn fetch(
    kind: Kind,
    url: &Url,
    from: &WorkerOrigin,
    network: &mut Network,
    clock: &PageClock,
) -> Result<Response, NoScript> {
    if !matches!(url.scheme(), "http" | "https") {
        log::warn!("the script {url} of a worker failed: not a URL of a script");
        return Err(NoScript::Failed);
    }
    let mut request = match kind {
        Kind::Own => {
            let mut request = Request::get(url.clone(), Destination::Worker);
            request.mode = RequestMode::SameOrigin;
            request.credentials = CredentialsMode::SameOrigin;
            request
        }
        Kind::Imported => Request::get(url.clone(), Destination::Script),
    };
    from.sign(&mut request);
    let response = match network.fetch_and_wait(clock, request, None) {
        Waited::Answer(completion) => completion.result,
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
    if script_type_is_refused(&response, kind == Kind::Imported) {
        return Err(NoScript::Failed);
    }
    Ok(response)
}

/// True for a script whose errors other scripts may not see (HTML "muted errors"): it came from
/// another origin, without CORS.
pub(super) fn has_muted_errors(url: &Url, origin: &Origin) -> bool {
    matches!(url.scheme(), "http" | "https") && url.origin() != *origin
}
