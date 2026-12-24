//! Diagnostics and the info log in Chromium's form (ADR 0061 section 6).
//!
//! One line per diagnostic, `ERROR: 0:LINE: 'TOKEN' : MESSAGE` or
//! `WARNING: ...`, each ended by `\n`; a log that is not empty ends with a
//! NUL character. A diagnostic without a place (Chromium's `unsupported
//! shader version`) is `ERROR: MESSAGE`.

use std::fmt::Write as _;

/// Whether a diagnostic fails the compile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// Fails the compile.
    Error,
    /// Stays in the log; the compile can still succeed.
    Warning,
}

/// A place as the log shows it: the source string number and the line,
/// both after `#line` (GLSL ES 3.00 §3.3, §3.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Location {
    /// The source string number: 0, unless `#line N S` changed it.
    pub string: i64,
    /// The line number.
    pub line: i64,
}

impl Location {
    /// Chromium's place for an empty translation unit (measured).
    pub const EMPTY_SOURCE: Self = Self { string: 1, line: 1 };
    /// Chromium's place for a missing `main` (measured).
    pub const NOWHERE: Self = Self {
        string: -1,
        line: -1,
    };
}

/// One diagnostic of a compile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    /// Error or warning.
    pub severity: Severity,
    /// Where; `None` for the few diagnostics that Chromium prints without a
    /// place.
    pub location: Option<Location>,
    /// The token that the log quotes ('' when there is none).
    pub token: String,
    /// The message.
    pub message: String,
    /// The byte offset in the source of the place, for source order.
    pub(crate) offset: usize,
}

impl Diagnostic {
    /// An error at a place.
    pub(crate) fn error(
        location: Location,
        offset: usize,
        token: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            severity: Severity::Error,
            location: Some(location),
            token: token.into(),
            message: message.into(),
            offset,
        }
    }

    /// A warning at a place.
    pub(crate) fn warning(
        location: Location,
        offset: usize,
        token: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            severity: Severity::Warning,
            ..Self::error(location, offset, token, message)
        }
    }

    /// An error without a place.
    pub(crate) fn unplaced(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            location: None,
            token: String::new(),
            message: message.into(),
            offset: 0,
        }
    }

    /// Appends the log line of this diagnostic.
    fn write_line(&self, out: &mut String) {
        out.push_str(match self.severity {
            Severity::Error => "ERROR: ",
            Severity::Warning => "WARNING: ",
        });
        if let Some(loc) = self.location {
            let _ = write!(out, "{}:{}: '{}' : ", loc.string, loc.line, self.token);
        }
        out.push_str(&self.message);
        out.push('\n');
    }
}

/// The info log of a list of diagnostics: "" when the list is empty.
pub(crate) fn info_log(diagnostics: &[Diagnostic]) -> String {
    let mut log = String::new();
    for d in diagnostics {
        d.write_line(&mut log);
    }
    if !log.is_empty() {
        log.push('\0');
    }
    log
}

/// The diagnostics that the log shows: the warnings that come before the
/// first error in source order or at its place (a warning of the token
/// that the error names; Chrome, measured), then that error (ADR 0061
/// section 6). Without an error, all warnings.
pub(crate) fn select(mut warnings: Vec<Diagnostic>, error: Option<Diagnostic>) -> Vec<Diagnostic> {
    if let Some(error) = error {
        warnings.retain(|w| w.offset <= error.offset);
        warnings.push(error);
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT4: Location = Location { string: 0, line: 4 };

    #[test]
    fn log_lines_and_nul() {
        assert_eq!(info_log(&[]), "");
        let e = Diagnostic::error(AT4, 0, "void", "syntax error");
        assert_eq!(info_log(&[e]), "ERROR: 0:4: 'void' : syntax error\n\0");
        let w = Diagnostic::warning(AT4, 0, "x", "unrecognized pragma");
        let u = Diagnostic::unplaced("unsupported shader version");
        assert_eq!(
            info_log(&[w, u]),
            "WARNING: 0:4: 'x' : unrecognized pragma\nERROR: unsupported shader version\n\0"
        );
        let m = Diagnostic::error(Location::NOWHERE, 0, "", "Missing main()");
        assert_eq!(info_log(&[m]), "ERROR: -1:-1: '' : Missing main()\n\0");
    }

    #[test]
    fn warnings_after_the_error_are_dropped() {
        let w1 = Diagnostic::warning(AT4, 10, "a", "w");
        let w2 = Diagnostic::warning(AT4, 30, "b", "w");
        let e = Diagnostic::error(AT4, 20, "c", "e");
        let kept = select(vec![w1.clone(), w2], Some(e.clone()));
        assert_eq!(kept, vec![w1, e]);
    }
}
