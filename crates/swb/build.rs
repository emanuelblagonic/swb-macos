//! Link settings of the `swb` binary.

/// The stack of the main thread on macOS, in bytes: as much as the page
/// thread of the headless mode gets (`PAGE_STACK` in `src/stack.rs`).
///
/// The GUI runs the page on the main thread, and the JavaScript engine needs
/// at least 8 MiB (ADR 0028 section 2). macOS gives a main thread 8,176 KiB
/// unless the executable asks for another size.
const MACOS_MAIN_STACK: usize = 16 * 1024 * 1024;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "macos") {
        println!("cargo:rustc-link-arg-bins=-Wl,-stack_size,{MACOS_MAIN_STACK:#x}");
    }
}
