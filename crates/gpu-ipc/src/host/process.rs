//! Starting the GPU process (ADR 0060 section 1): where the binary is, the
//! command line, the environment, the handshake (`Hello` with the build id,
//! then `Ready`), and the child, which is a real process or, in the unit
//! tests, a thread that plays the GPU process.
//!
//! The child's end of the control socket becomes its standard input: the
//! spawn puts it at descriptor 0 in the child only (`dup2` clears the
//! close-on-exec flag of that copy), so the command line says `--ipc-fd 0`
//! and the GPU process takes the socket from `std::io::stdin()` without
//! `unsafe` code. The browser's end keeps its close-on-exec flag.

use std::ffi::OsString;
use std::io::ErrorKind;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use crate::host::HostConfig;
use crate::host::wire::{Receive, receive_until, send_within};
use crate::message::{Ready, ToBrowser, ToGpu};
use crate::{BUILD_ID, PROTOCOL_VERSION};

/// The environment variable that names the GPU binary instead of the
/// browser's own executable (or, in tests, of `swb` next to the tests).
pub const GPU_BINARY_ENV: &str = "SWB_GPU_BINARY";
/// The environment variable that names the EGL vendor file of the tests
/// instead of the search for Mesa's.
pub const TEST_EGL_VENDOR_FILE_ENV: &str = "SWB_TEST_EGL_VENDOR_FILE";
/// Where glvnd's EGL vendor files are.
const EGL_VENDOR_DIR: &str = "/usr/share/glvnd/egl_vendor.d";

/// How the host starts its GPU process.
pub(crate) enum Launcher {
    /// `binary --gpu-process --ipc-fd 0`.
    Binary,
    /// A thread that gets the child's end of the control socket (unit
    /// tests: a fake GPU process).
    #[cfg(test)]
    Thread(std::sync::Arc<dyn Fn(UnixStream) + Send + Sync>),
}

/// A started GPU process.
pub(crate) enum Child {
    /// A real process.
    Process(std::process::Child),
    /// A thread of the unit tests; "killing" it shuts its control socket.
    #[cfg(test)]
    Thread {
        handle: std::thread::JoinHandle<()>,
        control: UnixStream,
    },
}

impl Child {
    /// The process id (0 for a thread).
    pub(crate) fn id(&self) -> u32 {
        match self {
            Child::Process(child) => child.id(),
            #[cfg(test)]
            Child::Thread { .. } => 0,
        }
    }

    /// How the child ended, if it did.
    pub(crate) fn try_status(&mut self) -> Option<String> {
        match self {
            Child::Process(child) => child.try_wait().ok().flatten().map(describe),
            #[cfg(test)]
            Child::Thread { handle, .. } => {
                handle.is_finished().then(|| "ended (thread)".to_owned())
            }
        }
    }

    /// Waits at most `timeout` for the child's end.
    pub(crate) fn wait_status(&mut self, timeout: Duration) -> Option<String> {
        let until = Instant::now() + timeout;
        loop {
            if let Some(status) = self.try_status() {
                return Some(status);
            }
            if Instant::now() >= until {
                return None;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Kills the child (`SIGKILL` to its PID: only this host's own child)
    /// and reaps it, polling for at most `limit`; gives how it ended, or
    /// `None` if it is not reaped yet (the caller keeps the child and tries
    /// again later: a process in an uninterruptible driver call can outlive
    /// `SIGKILL`, and the caller must not wait for it without a bound).
    pub(crate) fn kill_and_reap(&mut self, limit: Duration) -> Option<String> {
        match self {
            Child::Process(child) => {
                if let Ok(Some(status)) = child.try_wait() {
                    return Some(describe(status));
                }
                if let Err(error) = child.kill() {
                    log::debug!("kill of the GPU process {}: {error}", child.id());
                }
                let until = Instant::now() + limit;
                loop {
                    match child.try_wait() {
                        Ok(Some(status)) => return Some(describe(status)),
                        Ok(None) => {}
                        Err(error) => return Some(format!("not reaped: {error}")),
                    }
                    if Instant::now() >= until {
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            #[cfg(test)]
            Child::Thread { control, handle } => {
                // The thread reads its end of the control socket; the
                // shutdown ends it as a process's end would.
                let _ = control.shutdown(std::net::Shutdown::Both);
                let until = Instant::now() + limit;
                while !handle.is_finished() {
                    if Instant::now() >= until {
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Some("killed (thread)".to_owned())
            }
        }
    }
}

/// A readable form of an exit status: "exit status N" or "signal N".
fn describe(status: ExitStatus) -> String {
    match (status.code(), status.signal()) {
        (Some(code), _) => format!("exit status {code}"),
        (None, Some(signal)) => format!("signal {signal}"),
        _ => status.to_string(),
    }
}

/// The GPU binary of the browser: `SWB_GPU_BINARY`, else the browser's own
/// executable (`swb --gpu-process`).
pub fn browser_binary() -> std::io::Result<PathBuf> {
    match std::env::var_os(GPU_BINARY_ENV) {
        Some(path) => Ok(PathBuf::from(path)),
        None => std::env::current_exe(),
    }
}

/// The GPU binary of a test (ADR 0060 section 1): `SWB_GPU_BINARY`; else
/// `swb` in the parent of the test binary's directory (a test binary runs
/// from `target/<profile>/deps/`); else `fallback` (the tests of the crate
/// `swb` give `env!("CARGO_BIN_EXE_swb")`); else that parent's `swb`, which
/// then names the missing file in the error.
pub fn test_binary(fallback: Option<&Path>) -> PathBuf {
    if let Some(path) = std::env::var_os(GPU_BINARY_ENV) {
        return PathBuf::from(path);
    }
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.parent()?.join("swb")));
    match (beside, fallback) {
        (Some(path), _) if path.is_file() => path,
        (_, Some(fallback)) => fallback.to_owned(),
        (Some(path), None) => path,
        (None, None) => PathBuf::from("swb"),
    }
}

/// Mesa's EGL vendor file for the tests (llvmpipe only, ADR 0060 section
/// 11): `SWB_TEST_EGL_VENDOR_FILE`, else the file of
/// `/usr/share/glvnd/egl_vendor.d/` whose library is `libEGL_mesa`. The
/// error names what is missing.
pub fn mesa_vendor_file() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os(TEST_EGL_VENDOR_FILE_ENV) {
        return Ok(PathBuf::from(path));
    }
    let entries = std::fs::read_dir(EGL_VENDOR_DIR).map_err(|e| {
        format!("no EGL vendor directory {EGL_VENDOR_DIR} ({e}): install glvnd's libEGL and Mesa's EGL (libEGL_mesa)")
    })?;
    let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    files.sort();
    files
        .into_iter()
        .find(|path| {
            path.extension().is_some_and(|e| e == "json")
                && std::fs::read_to_string(path).is_ok_and(|text| text.contains("libEGL_mesa"))
        })
        .ok_or_else(|| {
            format!(
                "no vendor file of Mesa's EGL library (libEGL_mesa) in {EGL_VENDOR_DIR}: install Mesa's EGL, or set {TEST_EGL_VENDOR_FILE_ENV}"
            )
        })
}

/// The environment of the tests' GPU process: Mesa's vendor file (so glvnd
/// loads only Mesa, whose software renderer is llvmpipe), the software
/// renderer (`LIBGL_ALWAYS_SOFTWARE`, so that Mesa never picks a hardware
/// device) and two llvmpipe threads.
#[cfg(not(target_os = "macos"))]
pub(crate) fn test_environment() -> Result<Vec<(OsString, OsString)>, String> {
    let vendor = mesa_vendor_file()?;
    Ok(vec![
        (
            OsString::from("__EGL_VENDOR_LIBRARY_FILENAMES"),
            vendor.into_os_string(),
        ),
        (OsString::from("LIBGL_ALWAYS_SOFTWARE"), OsString::from("1")),
        (OsString::from("LP_NUM_THREADS"), OsString::from("2")),
    ])
}

/// A part of the renderer string of the tests' GPU process.
#[cfg(not(target_os = "macos"))]
pub(crate) const TEST_RENDERER: &str = "llvmpipe";

/// A part of the renderer string of the tests' GPU process on macOS:
/// Apple's software renderer (ADR 0179).
#[cfg(target_os = "macos")]
pub(crate) const TEST_RENDERER: &str = "Apple Software Renderer";

/// The environment of the tests' GPU process on macOS: Apple's software
/// renderer (`SWB_WEBGL_RENDERER` of `swb-gl-ffi`, ADR 0179).
#[cfg(target_os = "macos")]
#[allow(
    clippy::unnecessary_wraps,
    reason = "the signature of the Linux function, which can fail"
)]
pub(crate) fn test_environment() -> Result<Vec<(OsString, OsString)>, String> {
    Ok(vec![(
        OsString::from(swb_gl_ffi::RENDERER_ENV),
        OsString::from("software"),
    )])
}

/// Runs the tests' binary once (`--version`) before the first GPU process
/// of this test process (macOS). The first start of a binary that was just
/// built can take seconds on macOS (measured under load: more than the
/// 1.5 s that a test with a short deadline gives the process for its
/// `Hello`); every later start is fast. In the browser the GPU process is
/// the browser's own binary, which runs already. Errors do not matter
/// here: the start of the GPU process reports them.
#[cfg(target_os = "macos")]
pub(crate) fn run_once_before_tests(binary: &Path) {
    static DONE: std::sync::Once = std::sync::Once::new();
    DONE.call_once(|| {
        let child = {
            let _guard = SPAWN_LOCK
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            Command::new(binary)
                .arg("--version")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
        };
        if let Ok(mut child) = child {
            let _ = child.wait();
        }
    });
}

/// Makes a socket pair and starts processes one at a time (macOS). macOS
/// cannot make a socket with the close-on-exec flag in one step (no
/// `SOCK_CLOEXEC`): the standard library sets the flag after
/// `socketpair`. A process that another thread starts in between would
/// inherit the socket, and the end of a GPU process would then not close
/// its control socket. The lock closes that window for the sockets and the
/// processes of this crate.
#[cfg(target_os = "macos")]
static SPAWN_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A connected pair of Unix stream sockets, both close-on-exec.
pub(crate) fn socket_pair() -> std::io::Result<(UnixStream, UnixStream)> {
    #[cfg(target_os = "macos")]
    let _guard = SPAWN_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    UnixStream::pair()
}

/// Starts the child with `control` as its end of the control socket.
pub(crate) fn spawn(config: &HostConfig, control: UnixStream) -> Result<Child, String> {
    match &config.launcher {
        Launcher::Binary => {
            let mut command = Command::new(&config.binary);
            command.args(["--gpu-process", "--ipc-fd", "0"]);
            if config.test_commands {
                command.arg("--gpu-test-commands");
            }
            command
                .stdin(Stdio::from(OwnedFd::from(control)))
                .stdout(Stdio::null())
                .stderr(Stdio::inherit())
                .envs(config.env.iter().map(|(k, v)| (k, v)));
            #[cfg(target_os = "macos")]
            let _guard = SPAWN_LOCK
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let child = command.spawn().map_err(|e| match e.kind() {
                ErrorKind::NotFound => "does not exist".to_owned(),
                ErrorKind::PermissionDenied => "is not an executable file".to_owned(),
                _ => format!("could not be started: {e}"),
            })?;
            // `command` drops here: its copy of the child's socket end
            // closes, so the child holds the only one.
            Ok(Child::Process(child))
        }
        #[cfg(test)]
        Launcher::Thread(run) => {
            let run = std::sync::Arc::clone(run);
            let kept = control.try_clone().map_err(|e| e.to_string())?;
            let handle = std::thread::spawn(move || run(control));
            Ok(Child::Thread {
                handle,
                control: kept,
            })
        }
    }
}

/// Why a binary ends before its `Hello`.
const NOT_THE_GPU_PROCESS: &str = "the binary is not swb, or swb without the Cargo feature `webgl`";

/// The handshake on the control socket: `Hello` both ways (the protocol
/// version and the build id must be this browser's), then `Ready`. The
/// error says what went wrong (the caller adds the path).
pub(crate) fn handshake(
    control: &UnixStream,
    child: &mut Child,
    config: &HostConfig,
) -> Result<Ready, String> {
    let due = Instant::now() + config.deadline;
    let hello = ToGpu::Hello {
        version: PROTOCOL_VERSION,
        build_id: config.build_id,
    };
    if let Err(error) = send_within(control, &hello, &[], config.deadline) {
        // A binary that ends at once can do so before the send.
        let why = format!("{NOT_THE_GPU_PROCESS} ({error})");
        return Err(ended_early(child, "before its Hello", &why));
    }
    match receive_until(control, due) {
        Receive::Message(ToBrowser::Hello { version, build_id }) => {
            if version != PROTOCOL_VERSION {
                return Err(format!(
                    "speaks protocol version {version}, not {PROTOCOL_VERSION}: a different swb"
                ));
            }
            if build_id != config.build_id {
                return Err(format!(
                    "is a different build (build id {build_id:#018x}, this browser {:#018x}): rebuild swb with the Cargo feature `webgl`",
                    config.build_id
                ));
            }
        }
        Receive::Message(other) => {
            return Err(format!("answered Hello with {other:?}"));
        }
        Receive::Closed => {
            return Err(ended_early(child, "before its Hello", NOT_THE_GPU_PROCESS));
        }
        Receive::Timeout => {
            return Err(format!(
                "sent no Hello within {} s: the binary is not swb's GPU process",
                config.deadline.as_secs_f32()
            ));
        }
        Receive::Bad(error) => return Err(format!("sent a malformed Hello: {error}")),
    }
    match receive_until(control, due) {
        Receive::Message(ToBrowser::Ready(ready)) if ready.robust_access => Ok(*ready),
        Receive::Message(ToBrowser::Ready(_)) => Err("reports no robust buffer access".to_owned()),
        Receive::Message(other) => Err(format!("sent {other:?} instead of Ready")),
        Receive::Closed => Err(ended_early(
            child,
            "before Ready",
            "no EGL library, no display with OpenGL ES 3.0 and robust buffer access, or a driver crash (its stderr says more)",
        )),
        Receive::Timeout => Err(format!(
            "was not Ready within {} s",
            config.deadline.as_secs_f32()
        )),
        Receive::Bad(error) => Err(format!("sent a malformed Ready: {error}")),
    }
}

/// "ended (STATUS) WHEN: WHY", with the child's exit status when it comes
/// within a second.
fn ended_early(child: &mut Child, when: &str, why: &str) -> String {
    let status = child
        .wait_status(Duration::from_secs(1))
        .unwrap_or_else(|| "still running".to_owned());
    format!("ended ({status}) {when}: {why}")
}

/// The expected build id of a config: this build's.
pub(crate) const fn own_build_id() -> u64 {
    BUILD_ID
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A child that outlives its kill is given up after the limit, and
    /// reaped when it ends.
    #[test]
    fn the_reap_is_bounded() {
        let (control, _other) = UnixStream::pair().expect("a pair");
        let handle = std::thread::spawn(|| std::thread::sleep(Duration::from_millis(600)));
        let mut child = Child::Thread { handle, control };
        let start = Instant::now();
        assert!(child.kill_and_reap(Duration::from_millis(50)).is_none());
        assert!(start.elapsed() < Duration::from_millis(400));
        assert!(child.kill_and_reap(Duration::from_secs(5)).is_some());
    }
}
