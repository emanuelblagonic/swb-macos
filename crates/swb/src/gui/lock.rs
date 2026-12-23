//! The pointer lock in the window (M23 step 7b, ADR 0062 sections 3 to 5):
//! the grab of the mouse cursor, the relative motion, and the decisions of
//! when to grab, release and which Escape ends what.
//!
//! The engine asks (`PointerLockHost::Ask`): when a page's request waits
//! ([`Page::pointer_lock_pending`]) the window grabs the cursor, hides it, and
//! answers. While the grab holds, the window sends the raw motion of the mouse
//! (`DeviceEvent::MouseMotion`) as relative motion and not the absolute cursor
//! positions, and every click and wheel turn goes to the page. The grab ends
//! when the page no longer wants the lock, on Escape, and when the window
//! loses the focus. The decisions are plain functions with unit tests; the
//! window calls are in [`App`] methods.

use std::time::Instant;

use winit::window::CursorGrabMode;

use super::{App, POINTER_LOCK_NOTICE, ShownCursor};

/// What the window does about the page's lock request or its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LockStep {
    /// Nothing.
    Idle,
    /// A request waits: grab the cursor (if not grabbed) and answer.
    Answer,
    /// The page does not want the lock any more: release the grab.
    Release,
}

/// What the window and the engine say about the lock.
#[derive(Clone, Copy, Debug)]
pub(super) struct LockState {
    /// A request waits for the answer.
    pub(super) pending: bool,
    /// The window holds the grab.
    pub(super) grabbed: bool,
    /// [`swb_engine::Page::pointer_lock_wanted`].
    pub(super) wanted: bool,
    /// Answers or calls wait for the next rendering update: the lock is not
    /// active yet, so `wanted` is false for a moment after a granted answer.
    pub(super) queued: bool,
}

/// The step for the engine's state.
pub(super) fn lock_step(state: LockState) -> LockStep {
    if state.pending {
        LockStep::Answer
    } else if state.grabbed && !state.wanted && !state.queued {
        LockStep::Release
    } else {
        LockStep::Idle
    }
}

/// The end of the lock notice for an answer at `now`: every granted lock
/// shows it, a rejected one does not.
pub(super) fn lock_notice_end(now: Instant, granted: bool) -> Option<Instant> {
    granted.then(|| now + POINTER_LOCK_NOTICE)
}

/// What an Escape press ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EscapeTarget {
    /// The pointer lock (and its grab): the key goes to the browser.
    PointerLock,
    /// Fullscreen: the key goes to the browser.
    Fullscreen,
    /// Neither: the page gets the key.
    Page,
}

/// The target of an Escape press. With both a lock and fullscreen, the first
/// press ends the lock and the next one fullscreen (the order of Chromium).
pub(super) fn escape_target(lock: bool, fullscreen: bool) -> EscapeTarget {
    if lock {
        EscapeTarget::PointerLock
    } else if fullscreen {
        EscapeTarget::Fullscreen
    } else {
        EscapeTarget::Page
    }
}

/// The relative motion in CSS px for a raw motion `delta` of the device. X11
/// reports device units: they divide by the scale factor, so that a turn of
/// the hand gives the same `movementX` at every scale. The Wayland relative
/// pointer and macOS report logical units (`logical`): those are CSS px at 100 %
/// zoom already.
pub(super) fn motion_css(delta: (f64, f64), scale: f32, logical: bool) -> (f32, f32) {
    let divisor = if logical || scale <= 0.0 {
        1.0
    } else {
        f64::from(scale)
    };
    ((delta.0 / divisor) as f32, (delta.1 / divisor) as f32)
}

impl App {
    /// True while the window holds the cursor for a pointer lock: clicks and
    /// the wheel go to the page and the toolbar takes no input.
    pub(super) fn pointer_grabbed(&self) -> bool {
        self.grab.is_some()
    }

    /// Follows the page's lock: answers a request, releases the grab when
    /// the page's lock is gone. Called after each batch of events and each
    /// page update.
    pub(super) fn sync_pointer_lock(&mut self) {
        let step = lock_step(LockState {
            pending: self.page.pointer_lock_pending(),
            grabbed: self.pointer_grabbed(),
            wanted: self.page.pointer_lock_wanted(),
            queued: self.page.pointer_lock_queued(),
        });
        match step {
            LockStep::Idle => {}
            LockStep::Answer => {
                let granted = self.grab_cursor();
                // Each granted lock shows the notice, also when the grab
                // stays (exit and request in one task).
                if granted {
                    self.lock_notice_until = lock_notice_end(Instant::now(), true);
                }
                self.page.pointer_lock_answer(granted);
            }
            LockStep::Release => self.release_grab(),
        }
    }

    /// Grabs and hides the cursor: `Locked` where the platform has it
    /// (Wayland, macOS), else `Confined` (X11). False if the window has no focus or
    /// no mode works (the page gets its rejection).
    fn grab_cursor(&mut self) -> bool {
        if self.pointer_grabbed() {
            return true;
        }
        let Some(gfx) = &self.gfx else {
            return false;
        };
        if !self.window_focused {
            return false;
        }
        // macOS holds the cursor where it is, and a click goes to what is there: the
        // title bar or another window.
        #[cfg(target_os = "macos")]
        if !self.pointer_inside || (self.cursor.y as f32) < self.toolbar_height() * self.scale() {
            let (w, h) = self.window_pixels;
            let middle = winit::dpi::PhysicalPosition::new(w / 2, h / 2);
            if let Err(e) = gfx.window.set_cursor_position(middle) {
                log::debug!("pointer lock: the cursor did not move: {e}");
            }
        }
        let mode = [CursorGrabMode::Locked, CursorGrabMode::Confined]
            .into_iter()
            .find(|&mode| gfx.window.set_cursor_grab(mode).is_ok());
        let Some(mode) = mode else {
            log::warn!("pointer lock: the window cannot grab the cursor");
            return false;
        };
        log::debug!("pointer lock: the cursor is grabbed ({mode:?})");
        gfx.window.set_cursor_visible(false);
        self.grab = Some(mode);
        self.shown_cursor = ShownCursor::Hidden;
        // A drag in the address field or a held page button does not go on.
        self.selecting = false;
        self.toolbar.focused = false;
        true
    }

    /// Releases the grab and shows the cursor again. The page hovers what is
    /// under the cursor's real position again.
    pub(super) fn release_grab(&mut self) {
        let Some(_mode) = self.grab.take() else {
            return;
        };
        self.lock_notice_until = None;
        self.batch.take_motion();
        if let Some(gfx) = &self.gfx {
            if let Err(e) = gfx.window.set_cursor_grab(CursorGrabMode::None) {
                log::debug!("pointer lock: the grab did not release: {e}");
            }
            gfx.window.set_cursor_visible(true);
        }
        self.shown_cursor = ShownCursor::Hidden;
        self.restore_cursor();
        log::debug!("pointer lock: the cursor is released");
    }

    /// Sends the relative motion of the batch to the page.
    pub(super) fn apply_motion(&mut self) {
        let delta = self.batch.take_motion();
        if delta == (0.0, 0.0) || !self.pointer_grabbed() {
            return;
        }
        let (dx, dy) = motion_css(delta, self.scale(), self.motion_is_logical);
        self.page.pointer_motion(dx / self.zoom, dy / self.zoom);
    }

    /// Escape ends the pointer lock: the page sees no key, the grab ends at
    /// once and the page gets `pointerlockchange` at its next update.
    pub(super) fn end_lock_by_escape(&mut self) {
        self.page.end_pointer_lock(true);
        self.release_grab();
    }

    /// Ends a lock because the browser needs the cursor: another tab, a menu or a
    /// panel of the system.
    pub(super) fn end_lock(&mut self) {
        if self.lock_held() {
            self.page.end_pointer_lock(false);
            self.release_grab();
        }
    }

    /// The window lost the focus: the grab ends (the engine ends the lock
    /// with `Page::set_window_focus(false)`).
    pub(super) fn lock_focus_lost(&mut self) {
        self.release_grab();
    }

    /// True if an Escape press now ends a lock: the window holds the grab or
    /// the page wants the lock.
    pub(super) fn lock_held(&self) -> bool {
        self.pointer_grabbed() || self.page.pointer_lock_wanted()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waiting_request_is_answered_and_a_gone_lock_releases() {
        let step = |pending, grabbed, wanted, queued| {
            lock_step(LockState {
                pending,
                grabbed,
                wanted,
                queued,
            })
        };
        assert_eq!(step(true, false, true, false), LockStep::Answer);
        assert_eq!(step(false, false, false, false), LockStep::Idle);
        // Granted, not yet active (the answer waits for the update): the
        // grab stays.
        assert_eq!(step(false, true, false, true), LockStep::Idle);
        // Active.
        assert_eq!(step(false, true, true, false), LockStep::Idle);
        // The page exited, the element left, a new page.
        assert_eq!(step(false, true, false, false), LockStep::Release);
        // A request that waits while the grab holds (exit and request in
        // one task) is answered, not released.
        assert_eq!(step(true, true, true, false), LockStep::Answer);
    }

    #[test]
    fn each_granted_lock_shows_the_notice() {
        let t0 = Instant::now();
        assert_eq!(lock_notice_end(t0, true), Some(t0 + POINTER_LOCK_NOTICE));
        assert_eq!(lock_notice_end(t0, false), None);
    }

    #[test]
    fn escape_ends_the_lock_before_fullscreen() {
        assert_eq!(escape_target(true, true), EscapeTarget::PointerLock);
        assert_eq!(escape_target(true, false), EscapeTarget::PointerLock);
        assert_eq!(escape_target(false, true), EscapeTarget::Fullscreen);
        assert_eq!(escape_target(false, false), EscapeTarget::Page);
    }

    #[test]
    fn motion_is_in_css_px() {
        assert_eq!(motion_css((10.0, -4.0), 1.0, false), (10.0, -4.0));
        assert_eq!(motion_css((10.0, -4.0), 2.0, false), (5.0, -2.0));
        // Wayland: logical already.
        assert_eq!(motion_css((10.0, -4.0), 2.0, true), (10.0, -4.0));
        // A scale of zero cannot divide.
        assert_eq!(motion_css((3.0, 3.0), 0.0, false), (3.0, 3.0));
    }
}
