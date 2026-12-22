//! The error flags of a context (OpenGL ES 3.0.6 §2.5, WebGL 1 §5.14.3
//! `getError`, ADR 0060 section 3): one flag per error code; `getError`
//! returns the codes of the set flags lowest first (the order is the
//! implementation's choice) and clears each as it returns it. A lost
//! context returns `CONTEXT_LOST_WEBGL` once, then `NO_ERROR` (WebGL 1
//! §5.15.2).
//!
//! Chromium departs where its two layers of error flags meet (measured,
//! probe case `state-calls` of `tools/probes/webgl-design.json`, key
//! `errorsKept`): a code set by its client and again by its GPU process is
//! returned twice. swb has one layer.

use swb_gpu_ipc::ErrorCode;

/// `NO_ERROR`.
pub(crate) const NO_ERROR: u32 = 0;
/// `CONTEXT_LOST_WEBGL` (WebGL 1 §5.14).
pub(crate) const CONTEXT_LOST_WEBGL: u32 = 0x9242;

/// The flags of the codes of [`ErrorCode`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ErrorFlags {
    bits: u8,
    /// The context was lost and `getError` has not reported it yet.
    lost_pending: bool,
}

impl ErrorFlags {
    /// Sets the flag of `code`.
    pub(crate) fn set(&mut self, code: ErrorCode) {
        self.bits |= 1 << index(code);
    }

    /// The context was lost: the flags clear, and the next `getError`
    /// returns `CONTEXT_LOST_WEBGL`.
    pub(crate) fn lost(&mut self) {
        self.bits = 0;
        self.lost_pending = true;
    }

    /// `getError`: the lowest set code (cleared), or `NO_ERROR`.
    pub(crate) fn take(&mut self) -> u32 {
        if std::mem::take(&mut self.lost_pending) {
            return CONTEXT_LOST_WEBGL;
        }
        let Some(code) = ErrorCode::ALL
            .iter()
            .copied()
            .find(|&code| self.bits & (1 << index(code)) != 0)
        else {
            return NO_ERROR;
        };
        self.bits &= !(1 << index(code));
        code.gl()
    }
}

/// The bit of a code: its place in [`ErrorCode::ALL`] (lowest code first).
fn index(code: ErrorCode) -> u32 {
    ErrorCode::ALL
        .iter()
        .position(|&c| c == code)
        .and_then(|i| u32::try_from(i).ok())
        .expect("ErrorCode::ALL has every code once, fewer than 8")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_flag_per_code_lowest_first() {
        let mut flags = ErrorFlags::default();
        flags.set(ErrorCode::InvalidValue);
        flags.set(ErrorCode::InvalidEnum);
        flags.set(ErrorCode::InvalidEnum);
        flags.set(ErrorCode::OutOfMemory);
        assert_eq!(flags.take(), 0x0500);
        assert_eq!(flags.take(), 0x0501);
        assert_eq!(flags.take(), 0x0505);
        assert_eq!(flags.take(), NO_ERROR);
    }

    #[test]
    fn a_loss_is_reported_once_and_clears_the_flags() {
        let mut flags = ErrorFlags::default();
        flags.set(ErrorCode::InvalidOperation);
        flags.lost();
        assert_eq!(flags.take(), CONTEXT_LOST_WEBGL);
        assert_eq!(flags.take(), NO_ERROR);
    }
}
