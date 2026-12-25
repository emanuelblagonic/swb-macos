//! The parts of the GPU process that only macOS has (ADR 0179): the watch
//! on the process's memory, which stands for the `RLIMIT_DATA` of Linux,
//! an end of the process without a crash report, and the judgement of a
//! reset of the GPU.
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
use std::time::{Duration, Instant};

use swb_gl_ffi::{GL_GUILTY_CONTEXT_RESET, GL_NO_ERROR, GL_UNKNOWN_CONTEXT_RESET};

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

/// Work on the GPU that ran at least this long before the system dropped it
/// hung the GPU. Measured on an M1 Max: the system ends an endless shader
/// after 0.34 to 0.6 s (once 2.9 s), and for some time after such a hang
/// every work that is too long for it after 0.07 to 0.13 s.
const HANG_TIME: Duration = Duration::from_millis(250);
/// The time in which [`RESTART_LIMIT`] restarts of the GPU count.
const RESTART_WINDOW: Duration = Duration::from_secs(10);
/// The system itself ignores a process after two restarts and ends it at
/// its next work (measured); the browser would then blame the page with
/// the oldest flush, which may be another one.
const RESTART_LIMIT: usize = 2;
/// Contexts whose work goes in the same restart are seen within this time.
const SAME_RESTART: Duration = Duration::from_millis(50);

/// The restarts of the GPU that dropped work of this process (ADR 0179
/// section 11). The system marks every context whose work it drops, also
/// the ones that were only in the way, and all of them work on afterwards.
/// So a mark alone (`GL_UNKNOWN_CONTEXT_RESET`) loses a frame and nothing
/// else. The work is guilty if it held the GPU for [`HANG_TIME`] or if it
/// is the second restart within [`RESTART_WINDOW`]. The GL thread looks at
/// the oldest flush first, so the first mark of a restart is that of the
/// work that was there before the others; the other marks do not count.
#[derive(Debug, Default)]
pub(crate) struct Restarts(Vec<Instant>);

impl Restarts {
    /// The reset status that counts, of a context with the driver's
    /// `status` whose work ran for `ran` until `now`.
    pub(crate) fn judge(&mut self, status: u32, ran: Duration, now: Instant) -> u32 {
        if status != GL_UNKNOWN_CONTEXT_RESET {
            return status;
        }
        let age = |at: &Instant| now.saturating_duration_since(*at);
        if self.0.last().is_some_and(|at| age(at) < SAME_RESTART) {
            return GL_NO_ERROR;
        }
        self.0.retain(|at| age(at) < RESTART_WINDOW);
        self.0.push(now);
        log::debug!("the system dropped work that ran for {ran:?}");
        if ran >= HANG_TIME || self.0.len() >= RESTART_LIMIT {
            GL_GUILTY_CONTEXT_RESET
        } else {
            GL_NO_ERROR
        }
    }
}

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

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use swb_gl_ffi::{GL_GUILTY_CONTEXT_RESET, GL_NO_ERROR, GL_UNKNOWN_CONTEXT_RESET};

    use super::Restarts;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn work_that_held_the_gpu_is_guilty_at_once() {
        let now = Instant::now();
        let judge = |status, ran| Restarts::default().judge(status, MS(ran), now);
        assert_eq!(
            judge(GL_UNKNOWN_CONTEXT_RESET, 410),
            GL_GUILTY_CONTEXT_RESET
        );
        assert_eq!(judge(GL_UNKNOWN_CONTEXT_RESET, 85), GL_NO_ERROR);
        // Long work that the system did not end, and a context that it
        // ignores from now on.
        assert_eq!(judge(GL_NO_ERROR, 3000), GL_NO_ERROR);
        assert_eq!(judge(GL_GUILTY_CONTEXT_RESET, 1), GL_GUILTY_CONTEXT_RESET);
    }

    #[test]
    fn the_second_restart_in_ten_seconds_is_guilty() {
        let start = Instant::now();
        let run = |times: &[u64]| -> Vec<bool> {
            let mut restarts = Restarts::default();
            times
                .iter()
                .map(|&at| {
                    let status = restarts.judge(GL_UNKNOWN_CONTEXT_RESET, MS(80), start + MS(at));
                    status == GL_GUILTY_CONTEXT_RESET
                })
                .collect()
        };
        assert_eq!(run(&[0, 9000]), [false, true]);
        assert_eq!(run(&[0, 11_000]), [false; 2], "the first is too old");
        // Three contexts whose work went in one restart.
        assert_eq!(run(&[0, 1, 2]), [false; 3]);
        assert_eq!(run(&[0, 1, 100]), [false, false, true]);
    }
}
