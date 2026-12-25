//! The browser's side of the GPU process (ADR 0060 sections 1, 2 and 5).
//!
//! A [`GpuHost`] owns one GPU process: it starts it at the first need
//! (`process.rs`: the binary, the environment, the handshake with the
//! build id), kills and reaps it when a page sees a late reply or a send
//! that does not finish, a malformed message or its end, starts a new one
//! at the next need, and counts the ends: after [`PROCESS_END_LIMIT`]
//! ends, or after a process that did not reach `Ready`, WebGL is off for
//! the session. Dropping the last handle kills and reaps the process (a
//! child that `SIGKILL` does not bring down within 2 s is kept and reaped
//! later, never waited for while the host's lock is held).
//!
//! A [`Channel`] is one page's connection (`channel.rs`): its own socket,
//! command buffers and areas, its contexts and the deadlines of its
//! replies. Pages share the host (`GpuHost` is a cheap clone); each page
//! has its own channel. Nothing here maps a shared file: the browser
//! writes and reads them by offset (`SharedFile`).
//!
//! Blame (ADR 0060 section 5). The GPU process runs the work of all
//! channels in arrival order, so the page whose request is the oldest
//! outstanding one blocks the others, whichever page notices first. Each
//! channel publishes its oldest outstanding request (and its oldest
//! outstanding `Completed`) in a [`PageInfo`] that the host keeps for every
//! channel of the current process, also after the channel was dropped. When
//! the process ends, the host blames, once: after a passed deadline (of a
//! reply or of a send) the channel with the oldest outstanding request;
//! after a crash the channel with the oldest outstanding `Completed`, or,
//! when the process reported a reset, the channels with a guilty context.
//!
//! A page can have several channels: its own and one for each of its
//! workers that uses WebGL (ADR 0183 section 3; a worker has its own
//! thread, so it has its own socket). They share a [`PageAccount`]: the
//! blame count of the page, which every one of them raises and obeys, and
//! the number of the connected channels of its workers
//! ([`WORKER_CHANNEL_LIMIT`]; the page's own channel always has a place
//! there). The host counts the connected channels of all pages
//! ([`HOST_CHANNEL_LIMIT`], below the number that the GPU process takes),
//! so that no page makes the GPU process refuse a channel.

mod channel;
mod process;
#[cfg(test)]
mod tests;
mod wire;

use std::ffi::OsString;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

pub use channel::{Channel, Event, Loss};
pub use process::{
    GPU_BINARY_ENV, TEST_EGL_VENDOR_FILE_ENV, browser_binary, mesa_vendor_file, test_binary,
};

use crate::message::{Ready, ToGpu};
use process::{Child, Launcher};

/// How long the browser waits for a reply of the GPU process (ADR 0060
/// section 5).
pub const DEADLINE: Duration = Duration::from_secs(5);
/// The deadline of [`GpuHost::for_tests`]: long enough for a loaded test
/// machine; only the hang tests shorten it.
pub const TEST_DEADLINE: Duration = Duration::from_secs(30);
/// A page that is blamed this many times loses WebGL.
pub(crate) const PAGE_BLAME_LIMIT: u32 = 3;
/// After this many ends of the GPU process, WebGL is off for the session.
pub(crate) const PROCESS_END_LIMIT: u32 = 5;
/// The most connected channels of the workers of one page.
pub(crate) const WORKER_CHANNEL_LIMIT: u32 = 8;
/// The most connected channels of a host. The GPU process takes 64; the
/// difference is room for channels whose end the GPU process has not seen
/// yet.
pub(crate) const HOST_CHANNEL_LIMIT: u32 = 48;

/// How a [`GpuHost`] starts its process.
pub struct HostConfig {
    /// The `swb` binary that runs `--gpu-process`.
    pub binary: PathBuf,
    /// Extra environment variables of the child (the child inherits the
    /// browser's environment too).
    pub env: Vec<(OsString, OsString)>,
    /// The deadline of every reply.
    pub deadline: Duration,
    /// Adds `--gpu-test-commands` to the command line (tests only).
    pub test_commands: bool,
    /// The build id that the process must report (this build's; the tests
    /// of a stale binary change it).
    pub build_id: u64,
    launcher: Launcher,
}

impl HostConfig {
    /// The browser's settings for `binary`: no extra environment, the
    /// deadline of 5 s, no test commands.
    pub fn new(binary: PathBuf) -> HostConfig {
        HostConfig {
            binary,
            env: Vec::new(),
            deadline: DEADLINE,
            test_commands: false,
            build_id: process::own_build_id(),
            launcher: Launcher::Binary,
        }
    }

    /// The tests' settings: Mesa's EGL vendor file, the software renderer
    /// (`LIBGL_ALWAYS_SOFTWARE`) and two llvmpipe threads in the
    /// environment, the deadline of 30 s, the test commands. The
    /// binary is [`test_binary`] of `fallback`. Panics when Mesa's vendor
    /// file is missing (the message names it).
    pub fn for_tests(fallback: Option<&Path>) -> HostConfig {
        let env = process::test_environment().unwrap_or_else(|e| panic!("{e}"));
        HostConfig {
            env,
            deadline: TEST_DEADLINE,
            test_commands: true,
            ..HostConfig::new(test_binary(fallback))
        }
    }
}

impl std::fmt::Debug for HostConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostConfig")
            .field("binary", &self.binary)
            .field("env", &self.env)
            .field("deadline", &self.deadline)
            .field("test_commands", &self.test_commands)
            .finish_non_exhaustive()
    }
}

/// The errors of the host and its channels.
#[derive(Debug, thiserror::Error)]
pub enum HostError {
    /// WebGL is off for this browser session.
    #[error("WebGL is off for this session: {0}")]
    Disabled(String),
    /// This page was blamed too often and has no WebGL until it navigates.
    #[error("this page has no WebGL: it was blamed for {0} ends of the GPU process")]
    PageBlamed(u32),
    /// The workers of the page or the host have as many connected channels
    /// as they may have ([`WORKER_CHANNEL_LIMIT`], [`HOST_CHANNEL_LIMIT`]).
    #[error("no further channel to the GPU process: {0} are connected, the limit")]
    TooManyChannels(u32),
    /// The GPU process ended during the call; the channel's contexts are
    /// lost ([`Event::ContextLost`]).
    #[error("the GPU process ended")]
    ProcessEnded,
    /// The GPU process could not make the context.
    #[error("the GPU process could not make the context: {0}")]
    ContextFailed(String),
    /// The context does not exist or is lost.
    #[error("context {0} does not exist or is lost")]
    NoContext(u32),
    /// An argument outside the protocol (a record or data that is too
    /// large, a size of 0).
    #[error("{0}")]
    Protocol(#[from] crate::Error),
}

/// Why a GPU process ended, as the first channel that saw it reported it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EndCause {
    /// Killed after the deadline of a reply, or of a send that did not
    /// finish.
    Deadline,
    /// It ended by itself, or sent a malformed message.
    Crashed,
}

/// What the channels of one page share (see the module docs): the page's
/// own channel and the channels of its workers. Cheap to clone; the clones
/// are the same account.
#[derive(Clone, Debug, Default)]
pub struct PageAccount(Arc<Counts>);

#[derive(Debug, Default)]
struct Counts {
    /// How often the page was blamed for an end of the GPU process.
    blame: AtomicU32,
    /// The connected channels of the page's workers.
    workers: AtomicU32,
}

impl PageAccount {
    /// How often the page was blamed for an end of the GPU process.
    pub fn blame(&self) -> u32 {
        self.0.blame.load(Ordering::Relaxed)
    }

    /// The connected channels of the page's workers.
    pub fn worker_channels(&self) -> u32 {
        self.0.workers.load(Ordering::Relaxed)
    }

    /// Counts one more end of the GPU process for the page.
    fn blame_once(&self) -> u32 {
        self.0
            .blame
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1)
    }

    fn same(&self, other: &PageAccount) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// One connected channel in the counts of its host and, for the channel of
/// a worker, of its page; the drop gives the place back.
#[derive(Debug)]
pub(crate) struct ChannelSlot {
    /// The account of the page, for the channel of a worker.
    worker_of: Option<PageAccount>,
    host: Arc<AtomicU32>,
}

impl ChannelSlot {
    /// A place for one more channel on the host with the count `host`; for
    /// the channel of a worker (`worker_of` is the account of its page)
    /// also among the channels of the page's workers.
    fn take(
        worker_of: Option<&PageAccount>,
        host: &Arc<AtomicU32>,
    ) -> Result<ChannelSlot, HostError> {
        let add = |count: &AtomicU32, limit: u32| {
            count
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                    (n < limit).then_some(n + 1)
                })
                .map_err(HostError::TooManyChannels)
        };
        if let Some(account) = worker_of {
            add(&account.0.workers, WORKER_CHANNEL_LIMIT)?;
        }
        if let Err(error) = add(host, HOST_CHANNEL_LIMIT) {
            if let Some(account) = worker_of {
                account.0.workers.fetch_sub(1, Ordering::Relaxed);
            }
            return Err(error);
        }
        Ok(ChannelSlot {
            worker_of: worker_of.cloned(),
            host: Arc::clone(host),
        })
    }
}

impl Drop for ChannelSlot {
    fn drop(&mut self) {
        // Each drop follows its `take`, so the counts do not wrap.
        if let Some(account) = &self.worker_of {
            account.0.workers.fetch_sub(1, Ordering::Relaxed);
        }
        self.host.fetch_sub(1, Ordering::Relaxed);
    }
}

/// What the host knows of one channel: written by the channel, read by the
/// host when it assigns blame (see the module docs). Not used while the
/// host's lock is not held, except by the channel itself.
#[derive(Debug, Default)]
pub(crate) struct PageInfo {
    /// When the oldest reply that the process owes the page is due (send
    /// time + deadline; the order is the same as the send time's).
    pub(crate) oldest_due: Option<Instant>,
    /// The same for `Completed` replies only.
    pub(crate) oldest_completed_due: Option<Instant>,
    /// The process reported a reset to the page.
    pub(crate) reset: bool,
    /// The driver named a context of the page guilty of a reset.
    pub(crate) guilty: bool,
    /// The account of the channel's page.
    pub(crate) account: PageAccount,
    /// The channel is that of a worker of the page.
    pub(crate) worker: bool,
}

/// A page's [`PageInfo`], shared by its channel and the host.
pub(crate) type SharedPage = Arc<Mutex<PageInfo>>;

/// Locks a page's info.
pub(crate) fn lock_page(page: &SharedPage) -> MutexGuard<'_, PageInfo> {
    page.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A channel of a process: kept until the process ends.
struct Entry {
    generation: u64,
    page: u64,
    info: SharedPage,
}

/// A running GPU process.
struct Process {
    child: Child,
    control: UnixStream,
    ready: Arc<Ready>,
    generation: u64,
}

impl Process {
    /// Kills the process; gives the child if it is not reaped yet.
    fn stop(mut self) -> Option<Child> {
        if let Some(status) = self.child.kill_and_reap(REAP_LIMIT) {
            log::debug!("GPU process {} stopped: {status}", self.child.id());
            return None;
        }
        log::warn!(
            "GPU process {} was killed but not reaped within {} s; reaping later",
            self.child.id(),
            REAP_LIMIT.as_secs()
        );
        Some(self.child)
    }
}

/// How long a kill waits for the child to be reaped.
const REAP_LIMIT: Duration = Duration::from_secs(2);

/// The state behind a [`GpuHost`].
struct HostState {
    config: HostConfig,
    process: Option<Process>,
    /// The generation of the last process that was started (0: none).
    generation: u64,
    /// The ends of GPU processes in this session.
    ends: u32,
    /// Why WebGL is off, once it is.
    disabled: Option<String>,
    next_channel: u32,
    next_page: u64,
    /// The causes of the last ends, by generation.
    ended: Vec<(u64, EndCause)>,
    /// The channels of the running process (and their blame state).
    entries: Vec<Entry>,
    /// Killed children that were not reaped yet (tried again at the next
    /// start and when the host ends).
    unreaped: Vec<Child>,
}

impl Drop for HostState {
    fn drop(&mut self) {
        if let Some(process) = self.process.take() {
            self.unreaped.extend(process.stop());
        }
        for mut child in self.unreaped.drain(..) {
            if child.kill_and_reap(REAP_LIMIT).is_none() {
                log::warn!("GPU process {} could not be reaped", child.id());
            }
        }
    }
}

/// One GPU process of the browser and its restarts; cheap to clone (all
/// clones share the process). See the module docs.
#[derive(Clone)]
pub struct GpuHost {
    state: Arc<Mutex<HostState>>,
    deadline: Duration,
    /// The connected channels of all pages.
    channels: Arc<AtomicU32>,
}

impl std::fmt::Debug for GpuHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuHost")
            .field("deadline", &self.deadline)
            .finish_non_exhaustive()
    }
}

/// What a new channel gets from the host.
pub(crate) struct Connection {
    pub(crate) generation: u64,
    pub(crate) info: SharedPage,
    pub(crate) socket: UnixStream,
    /// macOS: the end of `socket` that went to the GPU process; the
    /// channel keeps it open until the process has it (`mac/channel.rs`).
    #[cfg(target_os = "macos")]
    pub(crate) peer_end: UnixStream,
    pub(crate) ready: Arc<Ready>,
    /// The channel's place in the counts; the link keeps it.
    pub(crate) slot: ChannelSlot,
}

impl GpuHost {
    /// A host that starts its process at the first need.
    pub fn new(config: HostConfig) -> GpuHost {
        let deadline = config.deadline;
        GpuHost {
            state: Arc::new(Mutex::new(HostState {
                config,
                process: None,
                generation: 0,
                ends: 0,
                disabled: None,
                next_channel: 1,
                next_page: 1,
                ended: Vec::new(),
                entries: Vec::new(),
                unreaped: Vec::new(),
            })),
            deadline,
            channels: Arc::default(),
        }
    }

    /// The tests' host (ADR 0060 section 11): [`HostConfig::for_tests`]
    /// with `deadline`, started at once. Panics with the cause when the
    /// process does not start or when its renderer is not llvmpipe, so
    /// that no test skips silently and none runs on a GPU.
    pub fn for_tests(fallback: Option<&Path>, deadline: Duration) -> GpuHost {
        GpuHost::start_for_tests(HostConfig {
            deadline,
            ..HostConfig::for_tests(fallback)
        })
    }

    /// A host of `config` (a [`HostConfig::for_tests`] that a test
    /// changed), started at once, with the checks of
    /// [`GpuHost::for_tests`].
    pub fn start_for_tests(config: HostConfig) -> GpuHost {
        #[cfg(target_os = "macos")]
        process::run_once_before_tests(&config.binary);
        let host = GpuHost::new(config);
        let ready = host.ready().unwrap_or_else(|e| panic!("{e}"));
        assert!(
            ready.renderer.contains(process::TEST_RENDERER),
            "the GPU process tests run on {} only, not on {:?}",
            process::TEST_RENDERER,
            ready.renderer
        );
        host
    }

    fn lock(&self) -> MutexGuard<'_, HostState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The deadline of every reply.
    pub fn deadline(&self) -> Duration {
        self.deadline
    }

    /// What the running process reported in `Ready`; starts the process if
    /// none runs.
    pub fn ready(&self) -> Result<Arc<Ready>, HostError> {
        let mut state = self.lock();
        start_if_needed(&mut state)?;
        state
            .process
            .as_ref()
            .map(|p| Arc::clone(&p.ready))
            .ok_or(HostError::ProcessEnded)
    }

    /// Why WebGL is off for the session, if it is.
    pub fn disabled(&self) -> Option<String> {
        self.lock().disabled.clone()
    }

    /// The ends of GPU processes in this session.
    pub fn process_ends(&self) -> u32 {
        self.lock().ends
    }

    /// The PID of the running process (tests).
    pub fn process_id(&self) -> Option<u32> {
        self.lock().process.as_ref().map(|p| p.child.id())
    }

    /// A new channel of the page with `account` (`worker`: of a worker of
    /// the page): its id and its shared state.
    pub(crate) fn new_page(&self, account: PageAccount, worker: bool) -> (u64, SharedPage) {
        let mut state = self.lock();
        state.next_page += 1;
        let info = PageInfo {
            account,
            worker,
            ..PageInfo::default()
        };
        (state.next_page, Arc::new(Mutex::new(info)))
    }

    /// The connected channels of all pages of the host.
    pub fn connected_channels(&self) -> u32 {
        self.channels.load(Ordering::Relaxed)
    }

    /// Opens a channel of the page `page` on the running process (started
    /// if needed): a new socket pair whose child end goes to the process
    /// with `Open`. The page's state is kept by the host until the process
    /// ends. The send has a timeout of the deadline, so that the lock is
    /// never held longer.
    pub(crate) fn connect(&self, page: u64, info: &SharedPage) -> Result<Connection, HostError> {
        let (account, worker) = {
            let info = lock_page(info);
            (info.account.clone(), info.worker)
        };
        let worker_of = worker.then_some(&account);
        let mut slot = Some(ChannelSlot::take(worker_of, &self.channels)?);
        let mut state = self.lock();
        let deadline = state.config.deadline;
        for _ in 0..2 {
            start_if_needed(&mut state)?;
            let channel = state.next_channel;
            state.next_channel = state.next_channel.wrapping_add(1).max(1);
            let process = state.process.as_ref().ok_or(HostError::ProcessEnded)?;
            let (socket, child_end) = process::socket_pair().map_err(crate::Error::Io)?;
            let open = ToGpu::Open { channel };
            let sent = wire::send_within(
                &process.control,
                &open,
                &[std::os::fd::AsFd::as_fd(&child_end)],
                deadline,
            );
            match sent {
                Ok(()) => {
                    let generation = process.generation;
                    let ready = Arc::clone(&process.ready);
                    // A new process: nothing is outstanding yet.
                    *lock_page(info) = PageInfo {
                        account: account.clone(),
                        worker,
                        ..PageInfo::default()
                    };
                    let Some(slot) = slot.take() else {
                        return Err(HostError::ProcessEnded);
                    };
                    state.entries.push(Entry {
                        generation,
                        page,
                        info: Arc::clone(info),
                    });
                    return Ok(Connection {
                        generation,
                        info: Arc::clone(info),
                        socket,
                        #[cfg(target_os = "macos")]
                        peer_end: child_end,
                        ready,
                        slot,
                    });
                }
                Err(error) => {
                    log::warn!("the GPU process did not take a channel: {error}");
                    let generation = process.generation;
                    record_end(&mut state, generation, wire::end_cause(&error));
                }
            }
        }
        Err(HostError::ProcessEnded)
    }

    /// Records that the process of `generation` ended (killing and reaping
    /// it if it is the running one) and assigns the blame, once per
    /// generation: the first cause that is recorded counts.
    pub(crate) fn process_ended(&self, generation: u64, cause: EndCause) {
        let mut state = self.lock();
        record_end(&mut state, generation, cause);
    }

    /// macOS: whether the process of `generation` is the running one and
    /// still holds its control socket (`mac/channel.rs`).
    #[cfg(target_os = "macos")]
    pub(crate) fn process_alive(&self, generation: u64) -> bool {
        let state = self.lock();
        state
            .process
            .as_ref()
            .is_some_and(|p| p.generation == generation && !wire::closed(&p.control))
    }
}

/// Starts a process unless one runs; a dead one counts as an end.
fn start_if_needed(state: &mut HostState) -> Result<(), HostError> {
    if let Some(reason) = &state.disabled {
        return Err(HostError::Disabled(reason.clone()));
    }
    reap_unreaped(state);
    if let Some(process) = state.process.as_mut() {
        if process.child.try_status().is_none() {
            return Ok(());
        }
        let generation = process.generation;
        record_end(state, generation, EndCause::Crashed);
        if let Some(reason) = &state.disabled {
            return Err(HostError::Disabled(reason.clone()));
        }
    }
    let (control, child_end) = process::socket_pair().map_err(crate::Error::Io)?;
    let path = state.config.binary.display().to_string();
    let mut unreaped = Vec::new();
    let started = process::spawn(&state.config, child_end).and_then(|mut child| {
        match process::handshake(&control, &mut child, &state.config) {
            Ok(ready) => Ok((child, ready)),
            Err(cause) => {
                if child.kill_and_reap(REAP_LIMIT).is_none() {
                    log::warn!("GPU process {} was not reaped; reaping later", child.id());
                    unreaped.push(child);
                }
                Err(cause)
            }
        }
    });
    state.unreaped.append(&mut unreaped);
    match started {
        Ok((child, ready)) => {
            state.generation += 1;
            log::debug!(
                "GPU process {} started: {} ({})",
                child.id(),
                ready.renderer,
                ready.version
            );
            state.process = Some(Process {
                child,
                control,
                ready: Arc::new(ready),
                generation: state.generation,
            });
            Ok(())
        }
        Err(cause) => {
            let reason = format!("the GPU process {path} {cause}");
            log::warn!("{reason}; WebGL is off for this session");
            state.disabled = Some(reason.clone());
            Err(HostError::Disabled(reason))
        }
    }
}

/// Tries to reap the killed children that were not reaped before, without
/// waiting.
fn reap_unreaped(state: &mut HostState) {
    state
        .unreaped
        .retain_mut(|child| child.kill_and_reap(Duration::ZERO).is_none());
}

/// Assigns the blame of the end of the process of `generation` (see the
/// module docs) and drops the process's entries.
fn assign_blame(state: &mut HostState, generation: u64, cause: EndCause) {
    let (mine, rest): (Vec<Entry>, Vec<Entry>) = std::mem::take(&mut state.entries)
        .into_iter()
        .partition(|e| e.generation == generation);
    state.entries = rest;
    let infos: Vec<(u64, MutexGuard<'_, PageInfo>)> =
        mine.iter().map(|e| (e.page, lock_page(&e.info))).collect();
    let reset = infos.iter().any(|(_, i)| i.reset || i.guilty);
    let blamed: Vec<usize> = match cause {
        EndCause::Deadline => oldest(&infos, |i| i.oldest_due),
        EndCause::Crashed if reset => (0..infos.len()).filter(|&n| infos[n].1.guilty).collect(),
        EndCause::Crashed => oldest(&infos, |i| i.oldest_completed_due),
    };
    let blamed_pages: Vec<u64> = blamed.iter().map(|&n| infos[n].0).collect();
    // One end counts once for a page, also when several of its channels
    // (its own and those of its workers) are guilty.
    let mut accounts: Vec<PageAccount> = Vec::new();
    for &index in &blamed {
        let account = &infos[index].1.account;
        if accounts.iter().any(|a| a.same(account)) {
            continue;
        }
        let blame = account.blame_once();
        log::warn!(
            "page {} is blamed for an end of the GPU process ({blame} of {PAGE_BLAME_LIMIT})",
            infos[index].0
        );
        accounts.push(account.clone());
    }
    log::debug!("blame of the end of generation {generation} ({cause:?}): {blamed_pages:?}");
}

/// The index of the page with the earliest of `key`, if any page has one.
fn oldest(
    infos: &[(u64, MutexGuard<'_, PageInfo>)],
    key: impl Fn(&PageInfo) -> Option<Instant>,
) -> Vec<usize> {
    infos
        .iter()
        .enumerate()
        .filter_map(|(n, (_, i))| key(i).map(|due| (due, n)))
        .min()
        .map(|(_, n)| n)
        .into_iter()
        .collect()
}

/// See [`GpuHost::process_ended`].
fn record_end(state: &mut HostState, generation: u64, cause: EndCause) {
    if state.ended.iter().any(|(g, _)| *g == generation) {
        return;
    }
    assign_blame(state, generation, cause);
    if state
        .process
        .as_ref()
        .is_some_and(|p| p.generation == generation)
        && let Some(process) = state.process.take()
    {
        state.unreaped.extend(process.stop());
    }
    state.ended.push((generation, cause));
    if state.ended.len() > 16 {
        state.ended.remove(0);
    }
    state.ends += 1;
    log::warn!(
        "the GPU process ended ({cause:?}); {} of {PROCESS_END_LIMIT} ends in this session",
        state.ends
    );
    if state.ends >= PROCESS_END_LIMIT && state.disabled.is_none() {
        let reason = format!("the GPU process ended {} times", state.ends);
        log::warn!("{reason}; WebGL is off for this session");
        state.disabled = Some(reason);
    }
}
