//! The input methods of a window: what winit has no call for. Both functions work
//! on the input context of the window's view.

use objc2_app_kit::{NSAllRomanInputSourcesLocaleIdentifier, NSTextInputContext, NSView};
use objc2_foundation::NSArray;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Drops the text that an input method composes in `window`, with its window of
/// candidates: the next key starts a new composition.
pub fn discard_composition(window: &impl HasWindowHandle) {
    with_context(window, NSTextInputContext::discardMarkedText);
}

/// Allows only keyboard layouts and no input methods with candidates in `window`
/// (`only` true), as for the password fields of macOS, or everything again. The
/// system changes to an allowed input source by itself. Dead keys and the Option
/// key work with every layout.
pub fn allow_only_layouts(window: &impl HasWindowHandle, only: bool) {
    with_context(window, |context| {
        // SAFETY: a constant of `AppKit` that is never null.
        let roman = unsafe { NSAllRomanInputSourcesLocaleIdentifier };
        let layouts = only.then(|| NSArray::from_slice(&[roman]));
        context.setAllowedInputSourceLocales(layouts.as_deref());
    });
}

/// Calls `run` with the input context of `window`, if it has one.
fn with_context(window: &impl HasWindowHandle, run: impl FnOnce(&NSTextInputContext)) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    // SAFETY: an `AppKit` window handle holds a valid `NSView`, which lives as long
    // as the borrow of the window; the handle comes from the main thread.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    if let Some(context) = view.inputContext() {
        run(&context);
    }
}
