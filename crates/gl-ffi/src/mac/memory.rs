//! The memory that this process uses (macOS, ADR 0179): its physical
//! footprint, from `proc_pid_rusage` of the system library (the public
//! header `libproc.h`). The GPU process watches it, because macOS has no
//! limit like the `RLIMIT_DATA` of Linux (`setrlimit` refuses the memory
//! limits or does not enforce them).

use std::ffi::c_void;

use crate::loader;

/// `struct rusage_info_v0` of `sys/resource.h`: what the flavor
/// `RUSAGE_INFO_V0` of `proc_pid_rusage` fills.
#[repr(C)]
#[derive(Default)]
struct RusageInfo {
    uuid: [u8; 16],
    user_time: u64,
    system_time: u64,
    pkg_idle_wkups: u64,
    interrupt_wkups: u64,
    pageins: u64,
    wired_size: u64,
    resident_size: u64,
    phys_footprint: u64,
    proc_start_abstime: u64,
    proc_exit_abstime: u64,
}

/// `RUSAGE_INFO_V0`.
const FLAVOR: i32 = 0;

/// The physical footprint of this process in bytes: the memory that the
/// system charges to it (the heap, the driver's memory for buffers,
/// textures and renderbuffers; measured, ADR 0179). `None` if the system
/// does not tell.
pub fn memory_footprint() -> Option<u64> {
    let functions = loader::process_functions()?;
    let pid = rustix::process::getpid().as_raw_nonzero().get();
    let mut info = RusageInfo::default();
    let buffer: *mut c_void = (&raw mut info).cast();
    // SAFETY: `buffer` points to a writable `rusage_info_v0`, which is what
    // the flavor 0 fills (96 bytes; the test checks the size); the process
    // is this one.
    let result = unsafe { (functions.pid_rusage)(pid, FLAVOR, buffer) };
    (result == 0).then_some(info.phys_footprint)
}

#[cfg(test)]
mod tests {
    use super::{RusageInfo, memory_footprint};

    #[test]
    fn the_footprint_follows_the_memory_in_use() {
        assert_eq!(size_of::<RusageInfo>(), 96);
        let before = memory_footprint().expect("a footprint");
        assert!(before > 1 << 20, "{before}");
        let block = vec![7u8; 64 << 20];
        let with = memory_footprint().expect("a footprint");
        assert_eq!(std::hint::black_box(&block)[1 << 20], 7);
        assert!(with >= before + (48 << 20), "{before} -> {with}");
        assert!(with < before + (512 << 20), "{before} -> {with}");
    }
}
