//! The parts of the GPU process that only macOS has (ADR 0179): the watch
//! on the process's memory, which stands for the `RLIMIT_DATA` of Linux,
//! and an end of the process without a crash report.
//!
//! macOS has no memory limit that a process can set for itself
//! (`setrlimit` refuses `RLIMIT_AS` and `RLIMIT_RSS` or does not enforce
//! them, and `RLIMIT_DATA` does not count mappings). The accelerated
//! renderer can make its memory grow without bound in one draw (about
//! 0.8 GB a second for `drawArrays(POINTS, 0, 2^31-1)`, measured). So a
//! thread reads the process's physical footprint and ends the process past
//! the limit; the browser then treats the end as any crash of the GPU
//! process (ADR 0060 section 5).

use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::LIMIT_SET;

/// What the process may add to its physical footprint after the display is
/// open. The browser counts at most 2 GiB for the pages' objects (ADR 0060
/// section 6). The footprint holds each buffer and renderbuffer once and,
/// on the software renderer, each texture twice (measured: 1 GiB of
/// textures adds 2.1 GiB there and 1.1 GiB on the accelerated renderer).
/// So: twice 2 GiB, and 1 GiB for the driver, its compiled shaders and the
/// process, as on Linux.
pub(crate) const MEMORY_HEADROOM: u64 = 5 << 30;

/// The time between two reads of the footprint: at the measured growth of
/// 0.8 GB a second, the process passes the limit by about 40 MB.
const WATCH_STEP: Duration = Duration::from_millis(50);

/// Starts the watch: a thread that ends the process when its footprint is
/// more than the footprint now plus [`MEMORY_HEADROOM`]. A `warn!` if the
/// system does not tell the footprint or the thread does not start (the
/// process then has no memory limit).
pub(crate) fn limit_memory() {
    let Some(start) = swb_gl_ffi::memory_footprint() else {
        log::warn!("the footprint of the GPU process is unknown: no memory limit");
        return;
    };
    let limit = start.saturating_add(MEMORY_HEADROOM);
    log::debug!(
        "the GPU process's memory limit: a footprint of {} MiB, from {} MiB now",
        limit >> 20,
        start >> 20
    );
    let watch = move || {
        loop {
            std::thread::sleep(WATCH_STEP);
            let now = swb_gl_ffi::memory_footprint().unwrap_or(0);
            if now > limit {
                log::error!(
                    "the GPU process uses {} MiB, more than its limit of {} MiB: ending",
                    now >> 20,
                    limit >> 20
                );
                end_process();
                std::process::abort();
            }
        }
    };
    match std::thread::Builder::new()
        .name("memory-watch".to_owned())
        .spawn(watch)
    {
        Ok(_) => LIMIT_SET.store(limit, Ordering::Relaxed),
        Err(error) => log::warn!("the GPU process's memory watch did not start: {error}"),
    }
}

/// Ends the process at once with `SIGKILL`, which leaves no crash report
/// (an abort would write one for each end on purpose). Returns only if the
/// signal could not be sent; the caller then aborts.
pub(crate) fn end_process() {
    let _ = rustix::process::kill_process(rustix::process::getpid(), rustix::process::Signal::KILL);
    // The signal ends the process before the sleep does.
    std::thread::sleep(Duration::from_secs(1));
}
