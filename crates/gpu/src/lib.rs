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
//! - `execute.rs`: one command record on a live context, with the checks
//!   against the driver's own limits and the driver's errors after it.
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
mod ids;
mod io;
mod server;

use std::ffi::OsString;
use std::io::Write as _;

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
    use super::{Options, parse_arguments};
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
}
