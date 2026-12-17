//! The console buffer of a page: the last lines that its scripts wrote, in their order
//! across runtimes and threads, and the limit of the lines that go to the log.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use swb_js::ConsoleLevel;

/// The most console messages that the buffer keeps (the oldest go first).
const MAX_CONSOLE_MESSAGES: usize = 1000;

/// The longest text of a console message in the buffer, in bytes (longer
/// texts are cut at a character boundary).
const MAX_CONSOLE_TEXT: usize = 16 << 10;

/// The most console lines and error reports of a document that the log
/// gets at their own level; the next ones go to the debug level, so that a
/// loop of `console.error` does not flood standard error.
const MAX_LOGGED_LINES: usize = 1000;

/// A line that a script wrote to the console, or an error report of the
/// runtime (uncaught exceptions are `Error` lines).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleMessage {
    /// The method that wrote it.
    pub level: ConsoleLevel,
    /// The text.
    pub text: String,
    /// The number of the frame of the document that wrote it (0 for the top
    /// level; [`crate::FrameHost`]). For a worker, the frame of its owner.
    pub frame: u32,
    /// The URL of the worker that wrote it; `None` for a document.
    pub worker: Option<Arc<str>>,
}

/// The console of a page. All threads of the page write to it. The lock is held for one
/// change of the list and never while a script runs or another lock is taken; the texts
/// are copied before it.
#[derive(Debug, Default)]
pub(crate) struct ConsoleBuffer {
    messages: Mutex<VecDeque<ConsoleMessage>>,
    /// The console lines and reports written to the log so far.
    logged: AtomicUsize,
}

impl ConsoleBuffer {
    /// True if the lock is not held now, by any thread.
    #[cfg(test)]
    pub(crate) fn is_unlocked(&self) -> bool {
        self.messages.try_lock().is_ok()
    }

    fn lock(&self) -> MutexGuard<'_, VecDeque<ConsoleMessage>> {
        self.messages.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The messages in the buffer, the oldest first.
    pub(crate) fn messages(&self) -> Vec<ConsoleMessage> {
        self.lock().iter().cloned().collect()
    }

    /// Adds a message to the buffer, within its limits.
    pub(crate) fn push(
        &self,
        frame: u32,
        worker: Option<&Arc<str>>,
        level: ConsoleLevel,
        line: &str,
    ) {
        let mut text = line;
        if text.len() > MAX_CONSOLE_TEXT {
            let mut end = MAX_CONSOLE_TEXT;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text = &text[..end];
        }
        let message = ConsoleMessage {
            level,
            text: text.to_owned(),
            frame,
            worker: worker.cloned(),
        };
        let mut messages = self.lock();
        if messages.len() >= MAX_CONSOLE_MESSAGES {
            messages.pop_front();
        }
        messages.push_back(message);
    }

    /// Writes a console line to the log (target `console`), with the URL of the worker in
    /// front if one wrote it.
    pub(crate) fn log_console(&self, worker: Option<&str>, level: ConsoleLevel, line: &str) {
        let level = match level {
            ConsoleLevel::Debug => log::Level::Debug,
            ConsoleLevel::Log | ConsoleLevel::Info => log::Level::Info,
            ConsoleLevel::Warn => log::Level::Warn,
            ConsoleLevel::Error => log::Level::Error,
        };
        match worker {
            Some(url) => self.log_line(level, &format!("[{}] {line}", short_url(url))),
            None => self.log_line(level, line),
        }
    }

    /// Writes a line to the log at `level`, or at the debug level after the
    /// first [`MAX_LOGGED_LINES`] lines of the page.
    pub(crate) fn log_line(&self, level: log::Level, line: &str) {
        let count = self.logged.fetch_add(1, Ordering::Relaxed);
        if count < MAX_LOGGED_LINES {
            log::log!(target: "console", level, "{line}");
            return;
        }
        if count == MAX_LOGGED_LINES {
            log::warn!(
                target: "console",
                "the document wrote {MAX_LOGGED_LINES} console lines; the next ones go to the debug log"
            );
        }
        log::debug!(target: "console", "{line}");
    }
}

/// The longest URL of a worker in a line of the log, in bytes: a `data:` URL holds the
/// whole script.
const MAX_LOGGED_URL: usize = 120;

/// The start of `url`, for the log.
pub(crate) fn short_url(url: &str) -> &str {
    let mut end = url.len().min(MAX_LOGGED_URL);
    while !url.is_char_boundary(end) {
        end -= 1;
    }
    &url[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Four threads write at the same time: the buffer keeps 1,000 lines, and those of one
    /// thread are in their order and are its last ones.
    #[test]
    fn the_buffer_keeps_the_last_lines_of_all_threads() {
        let console = ConsoleBuffer::default();
        std::thread::scope(|scope| {
            for frame in 0..4 {
                let console = &console;
                scope.spawn(move || {
                    for i in 0..900 {
                        console.push(frame, None, ConsoleLevel::Log, &i.to_string());
                    }
                });
            }
        });
        let messages = console.messages();
        assert_eq!(messages.len(), MAX_CONSOLE_MESSAGES);
        for frame in 0..4 {
            let lines: Vec<usize> = messages
                .iter()
                .filter(|m| m.frame == frame)
                .map(|m| m.text.parse().unwrap())
                .collect();
            assert!((900 - lines.len()..900).eq(lines));
        }
    }

    #[test]
    fn a_long_text_is_cut_at_a_character() {
        let console = ConsoleBuffer::default();
        console.push(
            3,
            None,
            ConsoleLevel::Warn,
            &"\u{20ac}".repeat(MAX_CONSOLE_TEXT),
        );
        let message = console.messages().remove(0);
        assert_eq!(message.text.len(), MAX_CONSOLE_TEXT - 1);
        assert_eq!((message.frame, message.level), (3, ConsoleLevel::Warn));
    }
}
