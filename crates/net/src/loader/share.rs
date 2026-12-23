//! [`SharedDownload`]: one download for several requests (ADR 0072
//! section 1).
//!
//! A preload (`link rel=preload`) and the request that uses it, or two script
//! elements with the same URL, need one download. The first request *leads*
//! ([`Share::lead`]): the loader fetches it. The others *follow*
//! ([`Share::follow`]): they never go to a worker. They wait in the
//! `SharedDownload` without a thread, or take the response that waits there,
//! and complete with ids of their own.
//!
//! - The owner (the document) decides which requests may share: the URL, the
//!   destination, the mode and the credentials must agree. The loader checks the
//!   last two and the origin again ([`SharedDownload::join`]). The response
//!   passed the checks of the leading request; each follower gets it filtered
//!   for itself ([`crate::Request::exposed_to_script`]).
//! - A download that is *kept* (a preload) holds its response for one later
//!   follower; its own completion then has only the first [`KEPT_PREFIX`]
//!   bytes of the body. Another download is over when it completes.
//! - A follower of a download that is over is fetched as any other request.
//! - A cancelled leader fails its followers with [`NetError::Aborted`]: the
//!   loader cancels the requests of a document together.
//!
//! <https://html.spec.whatwg.org/multipage/links.html#link-type-preload>

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use url::Origin;

use super::{Completion, Job};
use crate::budget::Reservation;
use crate::cors::ResponseKind;
use crate::error::NetError;
use crate::integrity::Integrity;
use crate::request::{CredentialsMode, Request, RequestMode};
use crate::response::Response;
use crate::slow::Late;

/// The length of the body in the completion of a kept download: enough to
/// recognize the file type.
pub const KEPT_PREFIX: usize = 256;

/// A download that several requests share: see the module comment.
pub struct SharedDownload {
    keep: bool,
    /// Those of the leading request.
    terms: OnceLock<Terms>,
    state: Mutex<State>,
}

/// What a request must have in common with the one that it follows: the checks
/// of the response depend on it.
#[derive(Debug, PartialEq, Eq)]
struct Terms {
    mode: RequestMode,
    credentials: CredentialsMode,
    origin: Option<Origin>,
}

impl Terms {
    fn of(request: &Request) -> Terms {
        Terms {
            mode: request.mode,
            credentials: request.credentials,
            origin: request.initiator.clone(),
        }
    }
}

enum State {
    /// The leader has not completed; these jobs follow it.
    Loading(Vec<Job>),
    /// The response of a kept download that nobody took.
    Kept(Box<Outcome>),
    /// Nothing is left to take.
    Over,
}

/// What a download gave.
pub(super) struct Outcome {
    pub(super) result: Result<Response, NetError>,
    pub(super) kind: ResponseKind,
    pub(super) late: Option<Late>,
    /// The integrity that the response has: the one of the leading request, if it
    /// passed.
    pub(super) checked: Option<Arc<Integrity>>,
    /// The memory of the document that the kept body holds.
    held: Option<Arc<Reservation>>,
}

impl Outcome {
    fn duplicate(&self) -> Outcome {
        Outcome {
            result: match &self.result {
                Ok(response) => Ok(response.clone()),
                Err(error) => Err(error.duplicate()),
            },
            kind: self.kind,
            late: self.late,
            checked: self.checked.clone(),
            held: self.held.clone(),
        }
    }
}

/// What a follower meets.
pub(super) enum Joined {
    /// It waits for the leader.
    Waits,
    /// The response is there.
    Ready(Box<Job>, Box<Outcome>),
    /// The download is over: the request goes its own way.
    Over(Box<Job>),
}

impl SharedDownload {
    /// A download that no request leads yet. `keep`: see the module comment.
    pub fn new(keep: bool) -> Arc<SharedDownload> {
        Arc::new(SharedDownload {
            keep,
            terms: OnceLock::new(),
            state: Mutex::new(State::Loading(Vec::new())),
        })
    }

    /// True until the leading request completes.
    pub fn is_loading(&self) -> bool {
        matches!(*self.lock(), State::Loading(_))
    }

    /// The length of the body that waits for a follower.
    pub fn kept_bytes(&self) -> usize {
        match &*self.lock() {
            State::Kept(outcome) => outcome.result.as_ref().map_or(0, |r| r.body.len()),
            _ => 0,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `request` leads the download.
    pub(super) fn begin(&self, request: &Request) {
        let _ = self.terms.set(Terms::of(request));
    }

    /// `job` follows the download, unless its mode, credentials or origin are not
    /// those of the leading request: the response passed other checks then.
    pub(super) fn join(&self, job: Job) -> Joined {
        if self.terms.get() != Some(&Terms::of(&job.request)) {
            log::warn!("{} cannot share a download", job.request.url);
            return Joined::Over(Box::new(job));
        }
        let mut state = self.lock();
        match &mut *state {
            State::Loading(waiting) => {
                waiting.push(job);
                Joined::Waits
            }
            State::Over => Joined::Over(Box::new(job)),
            State::Kept(_) => match std::mem::replace(&mut *state, State::Over) {
                State::Kept(outcome) => Joined::Ready(Box::new(job), outcome),
                _ => Joined::Over(Box::new(job)),
            },
        }
    }

    /// The leading request completed with `completion`: the completion that
    /// its owner gets, and the followers with their results.
    /// `checked` is the integrity that the response passed.
    pub(super) fn complete(
        &self,
        completion: Completion,
        checked: Option<Arc<Integrity>>,
    ) -> (Completion, Vec<(Job, Outcome)>) {
        let mut state = self.lock();
        let waiting = match std::mem::replace(&mut *state, State::Over) {
            State::Loading(waiting) => waiting,
            _ => Vec::new(),
        };
        if waiting.is_empty() && !self.keep {
            return (completion, Vec::new());
        }
        let mut outcome = Outcome {
            result: completion.result,
            kind: completion.kind,
            late: completion.late,
            checked,
            held: completion.reservation.clone(),
        };
        let own = if self.keep {
            match &outcome.result {
                Ok(response) => Ok(Response {
                    url: response.url.clone(),
                    status: response.status,
                    headers: response.headers.clone(),
                    body: response.body.iter().take(KEPT_PREFIX).copied().collect(),
                    redirected: response.redirected,
                }),
                Err(error) => Err(error.duplicate()),
            }
        } else {
            outcome.duplicate().result
        };
        let completion = Completion {
            result: own,
            ..completion
        };
        if waiting.is_empty() {
            *state = State::Kept(Box::new(outcome));
            return (completion, Vec::new());
        }
        drop(state);
        let mut answers = Vec::with_capacity(waiting.len());
        let last = waiting.len() - 1;
        for (index, job) in waiting.into_iter().enumerate() {
            if index == last {
                answers.push((job, outcome));
                break;
            }
            let copy = outcome.duplicate();
            answers.push((job, std::mem::replace(&mut outcome, copy)));
        }
        (completion, answers)
    }

    /// The leading request ended without a completion: its followers.
    pub(super) fn abandon(&self) -> Vec<Job> {
        match std::mem::replace(&mut *self.lock(), State::Over) {
            State::Loading(waiting) => waiting,
            _ => Vec::new(),
        }
    }
}

impl fmt::Debug for SharedDownload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = match &*self.lock() {
            State::Loading(waiting) => format!("loading, {} wait", waiting.len()),
            State::Kept(_) => "kept".to_owned(),
            State::Over => "over".to_owned(),
        };
        f.debug_struct("SharedDownload")
            .field("keep", &self.keep)
            .field("terms", &self.terms.get())
            .field("state", &state)
            .finish()
    }
}

/// The part of a request in a [`SharedDownload`].
#[derive(Debug, Clone)]
pub struct Share {
    pub(super) download: Arc<SharedDownload>,
    pub(super) leads: bool,
}

impl Share {
    /// The request that the loader fetches. One request leads a download.
    pub fn lead(download: &Arc<SharedDownload>) -> Share {
        Share {
            download: Arc::clone(download),
            leads: true,
        }
    }

    /// A request that takes the response of the leading one.
    pub fn follow(download: &Arc<SharedDownload>) -> Share {
        Share {
            download: Arc::clone(download),
            leads: false,
        }
    }
}

impl PartialEq for Share {
    fn eq(&self, other: &Self) -> bool {
        self.leads == other.leads && Arc::ptr_eq(&self.download, &other.download)
    }
}

impl Eq for Share {}
