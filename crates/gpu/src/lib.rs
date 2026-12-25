//! The GPU process of swb (ADR 0060) as a library: `swb --gpu-process
//! --ipc-fd 0` calls [`main`] first thing, before any other start-up of the
//! browser (no GUI, engine, network or window system). No `unsafe` code:
//! every call of the driver goes through `swb-gl-ffi`.
//!
//! - `io.rs`: the I/O threads. One reads the control socket (the
//!   handshake's socket, then `Open` with each page's channel socket) and
//!   ends the process at once (`std::process::exit`, no context destroyed)
//!   when the browser's end closes; one per channel reads its messages.
//!   All of them feed one queue in arrival order.
//! - `server.rs`: the GL thread (the process's main thread): the display,
//!   every context of every channel, the shared files, the flushes in the
//!   order of their arrival, a fence per flush and `Completed`, the reset
//!   status after each completed flush.
//! - `ids.rs`: the ids of each context as the decoder checks them (kept
//!   for a lost context too, so that its later records still decode).
//! - `execute/`: one command record on a live context, with the checks
//!   against the driver's own limits and the driver's errors after it
//!   (`objects.rs`: shaders, programs, uniforms, buffer data; `state.rs`:
//!   the fixed-function state and the draws; `textures.rs`;
//!   `framebuffers.rs`).
//! - `drawing.rs`: the drawing buffer of a context (ADR 0060 section 4):
//!   its buffers, the present into the frame image, reads, resizes and the
//!   clear of `preserveDrawingBuffer: false`.
//!
//! The process trusts nothing that it reads: a message that does not
//! decode ends its channel, a record that does not decode ends the
//! contexts of its channel, a record that the safe layer refuses or that
//! breaks a driver limit ends its context ([`swb_gpu_ipc::ToBrowser::ContextLost`]),
//! and none of them panics.

mod drawing;
mod execute;
mod extensions;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub(crate) use mac::{Restarts, limit_memory};
mod ids;
mod io;
mod server;

use std::ffi::OsString;
use std::io::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};

/// The command line of the GPU process (after the program name).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// The descriptor of the control socket: always 0, the standard input,
    /// where the browser's spawn puts it (so that no `unsafe` code takes
    /// ownership of a raw descriptor).
    pub ipc_fd: i32,
    /// `--gpu-test-commands`: the process takes the test-only messages
    /// (only with the Cargo feature `gpu-test-commands`).
    pub test_commands: bool,
}

/// Reads `--gpu-process --ipc-fd N [--gpu-test-commands]`.
pub fn parse_arguments(args: &[OsString]) -> Result<Options, String> {
    let mut ipc_fd = None;
    let mut test_commands = false;
    let mut rest = args.iter();
    if rest.next().is_none_or(|a| a != "--gpu-process") {
        return Err("the first argument is not --gpu-process".to_owned());
    }
    while let Some(arg) = rest.next() {
        match arg.to_str() {
            Some("--ipc-fd") => {
                let value = rest.next().and_then(|v| v.to_str()?.parse::<i32>().ok());
                ipc_fd = Some(value.ok_or("--ipc-fd needs a descriptor number")?);
            }
            Some("--gpu-test-commands") => test_commands = true,
            _ => return Err(format!("unknown argument {}", arg.to_string_lossy())),
        }
    }
    let ipc_fd = ipc_fd.ok_or("--ipc-fd is missing")?;
    if ipc_fd != 0 {
        return Err(format!(
            "--ipc-fd {ipc_fd}: the control socket must be descriptor 0 (the standard input)"
        ));
    }
    Ok(Options {
        ipc_fd,
        test_commands,
    })
}

/// The process's entry: logging, the arguments, then [`run`]; gives the
/// exit status.
pub fn main(args: &[OsString]) -> i32 {
    init_logging();
    match parse_arguments(args) {
        Ok(options) => run(&options),
        Err(error) => {
            log::error!("{error}");
            2
        }
    }
}

/// Runs the GPU process on the control socket of `options` until the
/// browser closes it; gives the exit status (the normal end is
/// `std::process::exit(0)` from the control reader).
pub fn run(options: &Options) -> i32 {
    let control = match io::control_socket(options.ipc_fd) {
        Ok(socket) => socket,
        Err(error) => {
            log::error!("no control socket: {error}");
            return 2;
        }
    };
    let test_commands = options.test_commands && cfg!(feature = "gpu-test-commands");
    if options.test_commands && !test_commands {
        log::warn!("--gpu-test-commands: this build has no test commands");
    }
    server::serve(control, test_commands)
}

/// What the process may add to its private writable memory (`RLIMIT_DATA`: the
/// heap and the private writable mappings, Linux 4.7 and later; not the
/// shared files of the protocol) after the display is open. The browser
/// counts what the pages ask the driver for (ADR 0060 section 6: at most
/// 2 GiB for a `GpuHost`); the driver's own memory is not counted, and a
/// draw can make it grow without bound (llvmpipe: about 2.4 GB a second
/// for `drawArrays(POINTS, 0, 2^31-1)`). Past the limit an
/// allocation fails: the driver reports `OUT_OF_MEMORY` (the context is
/// lost) or the process ends, and the browser goes on (ADR 0060 section
/// 5). 2 GiB for the pages and 1 GiB for the driver, its compiled shaders
/// and the process. The limit is relative to the size at the start, so
/// that the driver's own reservations there (the NVIDIA driver reserves
/// much address space) cannot make the start fail.
pub const MEMORY_HEADROOM: u64 = 3 << 30;

/// The limit that the process set (0: none), for the messages of failures.
static LIMIT_SET: AtomicU64 = AtomicU64::new(0);

/// The size in bytes of the line `VmData:` of the text of
/// `/proc/self/status` (given in kB).
#[cfg_attr(target_os = "macos", allow(dead_code, reason = "macOS has no /proc"))]
fn parse_vm_data(status: &str) -> Option<u64> {
    let line = status.lines().find_map(|l| l.strip_prefix("VmData:"))?;
    let kilobytes: u64 = line.trim().strip_suffix("kB")?.trim().parse().ok()?;
    kilobytes.checked_mul(1024)
}

/// Sets `RLIMIT_DATA` (soft and hard) to the process's data size now plus
/// [`MEMORY_HEADROOM`], unless a limit is lower already; a `warn!` if the
/// system refuses. Without the data size, the fixed [`MEMORY_HEADROOM`] is
/// the limit (a `warn!`).
#[cfg(not(target_os = "macos"))]
pub(crate) fn limit_memory() {
    let data = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| parse_vm_data(&text));
    let bytes = if let Some(data) = data {
        data.saturating_add(MEMORY_HEADROOM)
    } else {
        log::warn!(
            "the data size of the GPU process is unknown: the memory limit is the fixed {} MiB",
            MEMORY_HEADROOM >> 20
        );
        MEMORY_HEADROOM
    };
    set_data_limit(data, bytes);
}

/// Sets the limit to `bytes`, or keeps a lower one.
#[cfg(not(target_os = "macos"))]
fn set_data_limit(data: Option<u64>, bytes: u64) {
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
    let current = getrlimit(Resource::Data);
    let lower = |limit: Option<u64>| limit.map_or(bytes, |l| l.min(bytes));
    let wanted = Rlimit {
        current: Some(lower(current.current)),
        maximum: Some(lower(current.maximum)),
    };
    log::debug!(
        "the GPU process's memory limit (RLIMIT_DATA): {} MiB, from a data size of {} MiB",
        wanted.current.map_or(0, |l| l >> 20),
        data.map_or_else(|| "?".to_owned(), |d| (d >> 20).to_string())
    );
    match setrlimit(Resource::Data, wanted) {
        Ok(()) => LIMIT_SET.store(wanted.current.unwrap_or(0), Ordering::Relaxed),
        Err(error) => log::warn!("the GPU process's memory limit was not set: {error}"),
    }
}

/// Text for a failure message: names the memory limit when it is set, so
/// that a failure on another driver is easy to recognise (an allocation
/// that the limit refused).
pub(crate) fn limit_note() -> String {
    match LIMIT_SET.load(Ordering::Relaxed) {
        0 => String::new(),
        #[cfg(not(target_os = "macos"))]
        bytes => format!(" (the process's data limit is {} MiB)", bytes >> 20),
        #[cfg(target_os = "macos")]
        bytes => format!(" (the process's memory limit is {} MiB)", bytes >> 20),
    }
}

/// `log` with `env_logger` (`RUST_LOG`, default `warn`), each line with
/// the prefix `swb-gpu`.
fn init_logging() {
    let _ = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn"))
        .format(|out, record| {
            writeln!(
                out,
                "swb-gpu {} {}: {}",
                record.level(),
                record.target(),
                record.args()
            )
        })
        .try_init();
}

#[cfg(test)]
mod tests {
    use super::{Options, parse_arguments, parse_vm_data};
    use std::ffi::OsString;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_command_line() {
        assert_eq!(
            parse_arguments(&args(&["--gpu-process", "--ipc-fd", "0"])),
            Ok(Options {
                ipc_fd: 0,
                test_commands: false
            })
        );
        assert_eq!(
            parse_arguments(&args(&[
                "--gpu-process",
                "--ipc-fd",
                "0",
                "--gpu-test-commands"
            ])),
            Ok(Options {
                ipc_fd: 0,
                test_commands: true
            })
        );
        assert!(parse_arguments(&args(&["--gpu-process"])).is_err());
        assert!(parse_arguments(&args(&["--gpu-process", "--ipc-fd"])).is_err());
        assert!(parse_arguments(&args(&["--gpu-process", "--ipc-fd", "x"])).is_err());
        assert!(parse_arguments(&args(&["--gpu-process", "--ipc-fd", "5"])).is_err());
        assert!(parse_arguments(&args(&["--ipc-fd", "0"])).is_err());
        assert!(parse_arguments(&args(&["--gpu-process", "--ipc-fd", "0", "--x"])).is_err());
        assert!(parse_arguments(&args(&[])).is_err());
    }

    #[test]
    fn reads_the_data_size() {
        let status = "Name:\tswb\nVmData:\t  381952 kB\nVmStk:\t 132 kB\n";
        assert_eq!(parse_vm_data(status), Some(381_952 * 1024));
        assert_eq!(parse_vm_data("Name:\tswb\n"), None);
        assert_eq!(parse_vm_data("VmData:\tmany kB\n"), None);
        assert_eq!(parse_vm_data("VmData:\t5\n"), None);
    }
}
