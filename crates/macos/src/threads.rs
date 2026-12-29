//! What a thread that runs pages needs from macOS (ADR 0191).

use std::ffi::c_int;

use objc2::rc::autoreleasepool;

/// `qos_class_t` of `<sys/qos.h>`.
const USER_INTERACTIVE: u32 = 0x21;
const DEFAULT: u32 = 0x15;

unsafe extern "C" {
    /// `<pthread/qos.h>`.
    fn pthread_set_qos_class_self_np(class: u32, relative_priority: c_int) -> c_int;
}

/// Runs `work` and frees the objects that the frameworks of macOS gave it to use for
/// this long. A thread without an event loop needs it for each round of its work.
pub fn with_pool<T>(work: impl FnOnce() -> T) -> T {
    autoreleasepool(|_| work())
}

/// The user sees what the calling thread does (`true`), as for the main thread, or it
/// works for something behind that.
pub fn set_thread_shown(shown: bool) {
    let class = if shown { USER_INTERACTIVE } else { DEFAULT };
    // SAFETY: the function takes plain numbers and acts on the calling thread only.
    let status = unsafe { pthread_set_qos_class_self_np(class, 0) };
    if status != 0 {
        log::debug!("the thread keeps its importance: error {status}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_changes_its_importance() {
        unsafe extern "C" {
            fn qos_class_self() -> u32;
        }
        let of = |shown| {
            std::thread::spawn(move || {
                set_thread_shown(shown);
                // SAFETY: the function reads a property of the calling thread.
                unsafe { qos_class_self() }
            })
            .join()
            .expect("no panic")
        };
        assert_eq!(of(true), USER_INTERACTIVE);
        assert_eq!(of(false), DEFAULT);
        assert_eq!(with_pool(|| 7), 7);
    }
}
