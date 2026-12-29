//! The page's clipboard in a window: the system clipboard through `arboard`
//! (ADR 0073 section 11). The page runs the shortcuts (Ctrl+C, Ctrl+X,
//! Ctrl+V, Ctrl+Insert, Shift+Delete, Shift+Insert) and `execCommand("copy")`
//! through it, so that the `copy`, `cut` and `paste` events come first.

use std::cell::RefCell;
use std::rc::Rc;

use swb_engine::{ClipboardContents, SystemClipboard};

/// The longest text or markup that a paste reads, in bytes: another program
/// controls the clipboard.
const MAX_PASTE_BYTES: usize = 32 << 20;

/// The one system clipboard of the window: the [`SystemClipboardHandle`]s of the
/// pages and the fields of the browser (`App`) share it, so that the program has one owner
/// of the X11 clipboard. It opens at the first use and stays open (on X11 the
/// program serves the data while it owns the clipboard); a failed open is
/// tried again at the next use.
#[derive(Clone, Default)]
pub(super) struct SharedClipboard {
    clipboard: Rc<RefCell<Option<arboard::Clipboard>>>,
}

impl SharedClipboard {
    /// Runs `f` with the open clipboard; `None` if it cannot be opened.
    pub(super) fn with<R>(&self, f: impl FnOnce(&mut arboard::Clipboard) -> R) -> Option<R> {
        let mut slot = self.clipboard.borrow_mut();
        if slot.is_none() {
            *slot = arboard::Clipboard::new()
                .map_err(|e| log::warn!("cannot open the clipboard: {e}"))
                .ok();
        }
        slot.as_mut().map(f)
    }

    /// The text and the markup of the clipboard.
    pub(super) fn read(&self) -> ClipboardContents {
        let bounded = |s: String| (s.len() <= MAX_PASTE_BYTES).then_some(s);
        self.with(|clipboard| ClipboardContents {
            text: clipboard
                .get_text()
                .ok()
                .and_then(bounded)
                .unwrap_or_default(),
            html: clipboard.get().html().ok().and_then(bounded),
        })
        .unwrap_or_default()
    }

    /// Puts `contents` on the clipboard, if they have something.
    pub(super) fn write(&self, contents: &ClipboardContents) {
        if contents.text.is_empty() && contents.html.is_none() {
            return;
        }
        let result = self.with(|clipboard| match &contents.html {
            Some(html) => clipboard
                .set()
                .html(html.clone(), Some(contents.text.clone())),
            None => clipboard.set_text(contents.text.clone()),
        });
        if let Some(Err(e)) = result {
            log::warn!("cannot copy to the clipboard: {e}");
        }
    }
}

/// The system clipboard for [`swb_engine::Page::set_clipboard`].
pub(super) struct SystemClipboardHandle(pub(super) SharedClipboard);

impl SystemClipboard for SystemClipboardHandle {
    fn read(&mut self) -> ClipboardContents {
        self.0.read()
    }

    fn write(&mut self, contents: &ClipboardContents) {
        self.0.write(contents);
    }
}
