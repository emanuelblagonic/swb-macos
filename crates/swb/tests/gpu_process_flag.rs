//! `swb --gpu-process` of the binary of this test build (ADR 0060 section
//! 1), without EGL: a default build has no GPU process (it says so and
//! exits with status 2, and a `GpuHost` on it names the cause); a `webgl`
//! build refuses a command line that the browser never makes.

use std::process::Command;

fn swb() -> Command {
    Command::new(env!("CARGO_BIN_EXE_swb"))
}

#[cfg(not(feature = "webgl"))]
#[test]
fn a_default_build_has_no_gpu_process() {
    let output = swb()
        .args(["--gpu-process", "--ipc-fd", "0"])
        .output()
        .expect("swb runs");
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "swb: this build has no WebGL (no GPU process)\n"
    );
}

/// The host side does not exist on macOS (`Cargo.toml`).
#[cfg(not(any(feature = "webgl", target_os = "macos")))]
#[test]
fn a_host_on_a_default_build_names_the_cause() {
    let host = swb_gpu_ipc::GpuHost::new(swb_gpu_ipc::HostConfig::new(
        env!("CARGO_BIN_EXE_swb").into(),
    ));
    let error = host.ready().expect_err("no GPU process").to_string();
    assert!(error.contains(env!("CARGO_BIN_EXE_swb")), "{error}");
    assert!(error.contains("exit status 2"), "{error}");
    assert!(error.contains("`webgl`"), "{error}");
}

#[cfg(feature = "webgl")]
#[test]
fn the_gpu_process_refuses_other_command_lines() {
    for args in [
        &["--gpu-process"][..],
        &["--gpu-process", "--ipc-fd", "5"],
        &["--gpu-process", "--ipc-fd", "0", "--other"],
    ] {
        let output = swb()
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .expect("swb runs");
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
}
