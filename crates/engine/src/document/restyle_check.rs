//! The check mode of the targeted restyle (ADR 0041 section 6, ADR 0042
//! section 7), for tests: when it is on, each restyle after a state change
//! or after DOM changes that took the targeted path is compared with a full
//! restyle, and a difference panics; each paint-only frame is compared with
//! a full layout and display list, and each layout that took results of the
//! one before with a full layout (`paint_check.rs`). Only in
//! builds with debug assertions; release builds have no check and no cost.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);
static CHECKS: AtomicU64 = AtomicU64::new(0);
static PAINT_CHECKS: AtomicU64 = AtomicU64::new(0);
static LAYOUT_CHECKS: AtomicU64 = AtomicU64::new(0);

/// Turns the check mode on or off (for the whole process).
pub fn set_restyle_check(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// The number of targeted restyles that the check mode compared.
pub fn restyle_checks() -> u64 {
    CHECKS.load(Ordering::Relaxed)
}

/// The number of paint-only frames that the check mode compared with a
/// full layout and display list (ADR 0044 section 9).
pub fn paint_checks() -> u64 {
    PAINT_CHECKS.load(Ordering::Relaxed)
}

/// The number of layouts with results of the layout before that the check
/// mode compared with a layout without them (ADR 0190).
pub fn layout_checks() -> u64 {
    LAYOUT_CHECKS.load(Ordering::Relaxed)
}

pub(crate) fn count_paint() {
    PAINT_CHECKS.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn count_layout() {
    LAYOUT_CHECKS.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub(crate) fn count() {
    CHECKS.fetch_add(1, Ordering::Relaxed);
}
