//! Path data (`d`) for SMIL: the parse into segments, the serialization
//! that `getComputedStyle()` shows, and the interpolation of two paths
//! with the same commands (SVG Animations 2 §3.2.4 and SVG 2 §9.3, "path
//! data", <https://svgwg.org/svg2-draft/paths.html#PathData>).
//!
//! Two paths interpolate when, with relative commands made absolute, they
//! have the same command letters (and the same arc flags); otherwise the
//! value changes from one to the other at half the duration (measured:
//! cases `type-d-path-different-commands` and `d-rel-vs-abs` of
//! `tools/probes/smil.json` and `smil-3b.json`).

/// The most segments of one path value; a longer path is invalid.
pub(crate) const MAX_SEGMENTS: usize = 100_000;

/// One command with its numbers (SVG 2 §9.3): `cmd` is the letter (the
/// case tells relative from absolute), `args` holds the numbers in order.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Seg {
    cmd: u8,
    args: [f64; 7],
}

/// A path: the segments in order.
pub(crate) type Path = Vec<Seg>;

/// The number of numbers after a command letter (any case).
fn arity(cmd: u8) -> Option<usize> {
    Some(match cmd.to_ascii_uppercase() {
        b'M' | b'L' | b'T' => 2,
        b'H' | b'V' => 1,
        b'C' => 6,
        b'S' | b'Q' => 4,
        b'A' => 7,
        b'Z' => 0,
        _ => return None,
    })
}

/// A scanner over the bytes of path data.
struct Scanner<'a> {
    b: &'a [u8],
    i: usize,
}

impl Scanner<'_> {
    fn skip_separators(&mut self) {
        while self
            .b
            .get(self.i)
            .is_some_and(|c| matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0c | b','))
        {
            self.i += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    /// A number: sign, digits, fraction and exponent.
    fn number(&mut self) -> Option<f64> {
        self.skip_separators();
        let start = self.i;
        let digits = |s: &mut Self| {
            let from = s.i;
            while s.peek().is_some_and(|c| c.is_ascii_digit()) {
                s.i += 1;
            }
            s.i > from
        };
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.i += 1;
        }
        let whole = digits(self);
        let mut fraction = false;
        if self.peek() == Some(b'.') {
            self.i += 1;
            fraction = digits(self);
        }
        if !whole && !fraction {
            self.i = start;
            return None;
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let mark = self.i;
            self.i += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if !digits(self) {
                self.i = mark;
            }
        }
        let text = std::str::from_utf8(self.b.get(start..self.i)?).ok()?;
        text.parse::<f64>().ok().filter(|v| v.is_finite())
    }

    /// An arc flag: one `0` or `1`, with no separator needed after it.
    fn flag(&mut self) -> Option<f64> {
        self.skip_separators();
        let flag = match self.peek()? {
            b'0' => 0.0,
            b'1' => 1.0,
            _ => return None,
        };
        self.i += 1;
        Some(flag)
    }
}

/// Parses path data; `None` if it has an error (SMIL: the animation has no
/// effect), too many segments, or does not start with a `moveto`.
pub(crate) fn parse(text: &str) -> Option<Path> {
    let mut path = Path::new();
    parse_into(text, &mut path)?;
    (!path.is_empty()).then_some(path)
}

/// The segments of path data up to its first error (SVG 2 §9.5.4: they render).
pub(crate) fn parse_start(text: &str) -> Path {
    let mut path = Path::new();
    let _ = parse_into(text, &mut path);
    path
}

/// Appends the segments of the path data `text` to `path`; `None` at the first error.
fn parse_into(text: &str, path: &mut Path) -> Option<()> {
    let mut s = Scanner {
        b: text.as_bytes(),
        i: 0,
    };
    let mut cmd: Option<u8> = None;
    loop {
        s.skip_separators();
        let Some(c) = s.peek() else { break };
        if c.is_ascii_alphabetic() {
            arity(c)?;
            if path.is_empty() && !c.eq_ignore_ascii_case(&b'M') {
                return None;
            }
            s.i += 1;
            cmd = Some(c);
            if c.eq_ignore_ascii_case(&b'Z') {
                path.push(Seg {
                    cmd: c,
                    args: [0.0; 7],
                });
                cmd = None;
                continue;
            }
        }
        // Numbers after a letter repeat the command (`M` repeats as `L`).
        let current = cmd?;
        let n = arity(current)?;
        let mut args = [0.0; 7];
        for (k, slot) in args.iter_mut().enumerate().take(n) {
            let flag = current.eq_ignore_ascii_case(&b'A') && (k == 3 || k == 4);
            *slot = if flag { s.flag()? } else { s.number()? };
        }
        path.push(Seg { cmd: current, args });
        cmd = Some(match current {
            b'M' => b'L',
            b'm' => b'l',
            other => other,
        });
        if path.len() > MAX_SEGMENTS {
            return None;
        }
    }
    Some(())
}

/// The text of a path as Chromium's computed `d` shows it: the letter and
/// the numbers of each segment separated by single spaces.
pub(crate) fn serialize(path: &[Seg]) -> String {
    let mut out = String::with_capacity(path.len() * 12);
    for seg in path {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push(char::from(seg.cmd));
        for v in seg.args.iter().take(arity(seg.cmd).unwrap_or(0)) {
            out.push(' ');
            out.push_str(&super::values::number_text(*v));
        }
    }
    out
}

/// `path` with every relative command made absolute (`h` becomes `H`).
pub(crate) fn absolute(path: &[Seg]) -> Path {
    let (mut x, mut y) = (0.0, 0.0);
    let (mut start_x, mut start_y) = (0.0, 0.0);
    let mut out = Path::with_capacity(path.len());
    for seg in path {
        let rel = seg.cmd.is_ascii_lowercase();
        let upper = seg.cmd.to_ascii_uppercase();
        let mut a = seg.args;
        if rel {
            let (ox, oy) = (x, y);
            match upper {
                b'M' | b'L' | b'T' => {
                    a[0] += ox;
                    a[1] += oy;
                }
                b'H' => a[0] += ox,
                b'V' => a[0] += oy,
                b'C' => {
                    for k in [0, 2, 4] {
                        a[k] += ox;
                        a[k + 1] += oy;
                    }
                }
                b'S' | b'Q' => {
                    for k in [0, 2] {
                        a[k] += ox;
                        a[k + 1] += oy;
                    }
                }
                b'A' => {
                    a[5] += ox;
                    a[6] += oy;
                }
                _ => {}
            }
        }
        match upper {
            b'M' => {
                (x, y) = (a[0], a[1]);
                (start_x, start_y) = (x, y);
            }
            b'L' | b'T' => (x, y) = (a[0], a[1]),
            b'H' => x = a[0],
            b'V' => y = a[0],
            b'C' => (x, y) = (a[4], a[5]),
            b'S' | b'Q' => (x, y) = (a[2], a[3]),
            b'A' => (x, y) = (a[5], a[6]),
            _ => (x, y) = (start_x, start_y),
        }
        out.push(Seg {
            cmd: upper,
            args: a,
        });
    }
    out
}

/// True if `a` and `b` (absolute) have the same commands (the arc flags
/// may differ: they switch at half; measured: `d-arc`).
pub(crate) fn compatible(a: &[Seg], b: &[Seg]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(p, q)| p.cmd == q.cmd)
}

/// The path between the compatible absolute paths `a` and `b` at `t`.
pub(crate) fn lerp(a: &[Seg], b: &[Seg], t: f64) -> Path {
    a.iter()
        .zip(b)
        .map(|(p, q)| {
            let n = arity(p.cmd).unwrap_or(0);
            let mut args = p.args;
            for (k, slot) in args.iter_mut().enumerate().take(n) {
                let (from, to) = (p.args[k], q.args[k]);
                *slot = if p.cmd == b'A' && (k == 3 || k == 4) {
                    // The arc flags switch at half.
                    if t < 0.5 { from } else { to }
                } else {
                    from + (to - from) * t
                };
            }
            Seg { cmd: p.cmd, args }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_serialize() {
        let p = parse("M10 10L50,10 50 50Z").unwrap();
        assert_eq!(serialize(&p), "M 10 10 L 50 10 L 50 50 Z");
        let p = parse("m10 10 l80 0 0 80 z").unwrap();
        assert_eq!(serialize(&p), "m 10 10 l 80 0 l 0 80 z");
        assert_eq!(serialize(&absolute(&p)), "M 10 10 L 90 10 L 90 90 Z");
        let arc = parse("M0 0a1 1 0 011 1").unwrap();
        assert_eq!(serialize(&arc), "M 0 0 a 1 1 0 0 1 1 1");
        assert!(parse("L10 10").is_none());
        assert!(parse("M10").is_none());
        assert!(parse("M10 10 X").is_none());
        assert!(parse("").is_none());
    }

    #[test]
    fn interpolation() {
        let a = absolute(&parse("M10 10 L50 10 L50 50 Z").unwrap());
        let b = absolute(&parse("m10 10 l80 0 l0 80 z").unwrap());
        assert!(compatible(&a, &b));
        assert_eq!(serialize(&lerp(&a, &b, 0.5)), "M 10 10 L 70 10 L 70 70 Z");
        let c = absolute(&parse("M10 10 H90 V90 Z").unwrap());
        assert!(!compatible(&a, &c));
    }

    #[test]
    fn hostile_paths() {
        let long = "M0 0".to_owned() + &" L1 1".repeat(MAX_SEGMENTS + 5);
        assert!(parse(&long).is_none());
        assert!(parse("M1e999 0").is_none());
    }
}
