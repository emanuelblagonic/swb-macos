//! Characters and lines: the first phases of compilation (GLSL ES 3.00
//! §3.1 phases 4 to 6, §3.2, §3.3;
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>).
//!
//! A cursor over the source that turns each newline into `'\n'`, joins
//! lines at a backslash before a newline, and counts lines. CR, LF and CR LF
//! end one line each. Departure from §3.1, which also makes LF CR one
//! newline: Chromium counts LF CR as two (measured, case `front-end`,
//! `lfcr-lines`), and swb follows Chromium so that error lines agree.

/// A position in the source with its physical line (1 for the first).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Chars<'a> {
    src: &'a str,
    pos: usize,
    line: u32,
}

impl<'a> Chars<'a> {
    pub(crate) fn new(src: &'a str) -> Self {
        let mut chars = Self {
            src,
            pos: 0,
            line: 1,
        };
        chars.skip_continuations();
        chars
    }

    /// The byte offset of the next character.
    pub(crate) fn offset(&self) -> usize {
        self.pos
    }

    /// The physical line of the next character.
    pub(crate) fn line(&self) -> u32 {
        self.line
    }

    /// The next character; every newline form reads as `'\n'`.
    pub(crate) fn peek(&self) -> Option<char> {
        let c = self.src[self.pos..].chars().next()?;
        Some(if c == '\r' { '\n' } else { c })
    }

    /// The character after the next one.
    pub(crate) fn peek2(&self) -> Option<char> {
        let mut next = *self;
        next.bump();
        next.peek()
    }

    /// Takes the next character.
    pub(crate) fn bump(&mut self) -> Option<char> {
        let c = self.src[self.pos..].chars().next()?;
        self.pos += c.len_utf8();
        let c = match c {
            '\r' => {
                if self.src.as_bytes().get(self.pos) == Some(&b'\n') {
                    self.pos += 1;
                }
                self.line += 1;
                '\n'
            }
            '\n' => {
                self.line += 1;
                '\n'
            }
            c => c,
        };
        self.skip_continuations();
        Some(c)
    }

    /// Skips every backslash that comes right before a newline, with the
    /// newline (§3.3). The removal is not recursive: only backslashes of
    /// the source count.
    fn skip_continuations(&mut self) {
        let bytes = self.src.as_bytes();
        while bytes.get(self.pos) == Some(&b'\\') {
            match bytes.get(self.pos + 1) {
                Some(b'\r') => {
                    self.pos += if bytes.get(self.pos + 2) == Some(&b'\n') {
                        3
                    } else {
                        2
                    };
                }
                Some(b'\n') => self.pos += 2,
                _ => return,
            }
            self.line += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(src: &str) -> Vec<(char, u32)> {
        let mut chars = Chars::new(src);
        let mut out = Vec::new();
        loop {
            let line = chars.line();
            let Some(c) = chars.bump() else { break };
            out.push((c, line));
        }
        out
    }

    #[test]
    fn newline_forms() {
        assert_eq!(read("a\nb"), [('a', 1), ('\n', 1), ('b', 2)]);
        assert_eq!(read("a\rb"), [('a', 1), ('\n', 1), ('b', 2)]);
        assert_eq!(read("a\r\nb"), [('a', 1), ('\n', 1), ('b', 2)]);
        // LF CR is two newlines, as in Chromium.
        assert_eq!(read("a\n\rb"), [('a', 1), ('\n', 1), ('\n', 2), ('b', 3)]);
    }

    #[test]
    fn continuations_join_lines_and_count_them() {
        assert_eq!(read("a\\\nb"), [('a', 1), ('b', 2)]);
        assert_eq!(read("a\\\r\nb\\\rc"), [('a', 1), ('b', 2), ('c', 3)]);
        assert_eq!(read("\\\n\\\nx"), [('x', 3)]);
        // Not recursive: the first backslash stays.
        assert_eq!(read("\\\\\n\n"), [('\\', 1), ('\n', 2)]);
        assert_eq!(read("a\\b"), [('a', 1), ('\\', 1), ('b', 1)]);
    }

    #[test]
    fn peeks_and_non_ascii() {
        let chars = Chars::new("/\\\n*é");
        assert_eq!(chars.peek(), Some('/'));
        assert_eq!(chars.peek2(), Some('*'));
        assert_eq!(read("é\n"), [('é', 1), ('\n', 1)]);
    }
}
