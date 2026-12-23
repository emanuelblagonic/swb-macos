//! Clicks in a title bar that the window draws itself.

use std::sync::Once;

use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{ffi, sel};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Lets the content of `window` get the clicks in its title bar, for a window
/// whose content lies under a transparent title bar. (`AppKit` moves the window
/// for a press there if the view under it says so, which is the default.) The
/// window moves with `drag_window` instead.
pub fn take_title_bar(window: &impl HasWindowHandle) {
    static ONCE: Once = Once::new();
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    // SAFETY: an `AppKit` window handle holds a valid `NSView`, which lives as long
    // as the borrow of the window; the handle comes from the main thread.
    let view: &AnyObject = unsafe { handle.ns_view.cast().as_ref() };
    let class = view.class();
    ONCE.call_once(|| add_method(class));
}

/// Answers `mouseDownCanMoveWindow` of the class with NO.
fn add_method(class: &AnyClass) {
    extern "C-unwind" fn no(_this: *mut AnyObject, _selector: Sel) -> Bool {
        Bool::NO
    }
    // SAFETY: the function has the arguments and the result of the method, which
    // the type encoding `c@:` (or `B@:` on Apple silicon) states.
    let method: Imp = unsafe {
        std::mem::transmute::<extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool, Imp>(no)
    };
    let types = if cfg!(target_arch = "aarch64") {
        c"B@:"
    } else {
        c"c@:"
    };
    let class: *const AnyClass = class;
    // SAFETY: a registered class; the runtime copies the type string. The class has
    // no such method of its own (it inherits it), else the call changes nothing.
    let added = unsafe {
        ffi::class_addMethod(
            class.cast_mut(),
            sel!(mouseDownCanMoveWindow),
            method,
            types.as_ptr(),
        )
    };
    if !added.as_bool() {
        log::debug!("the view answers mouseDownCanMoveWindow itself");
    }
}
