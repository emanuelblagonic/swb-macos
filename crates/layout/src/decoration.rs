//! What the lines of `text-decoration` of HTML text and of SVG text share: the gaps around
//! glyphs (`text-decoration-skip-ink`, ADR 0218).

/// The widest space between a glyph and a line, in device pixels.
pub const MAX_SPACE: f32 = 13.0;

/// The parts of the line `ends` that are in none of `gaps`, which are sorted.
pub fn between(gaps: &[(f32, f32)], ends: (f32, f32)) -> Vec<(f32, f32)> {
    let mut parts = Vec::with_capacity(gaps.len() + 1);
    let mut from = ends.0;
    for &(left, right) in gaps {
        if left > from {
            parts.push((from, left.min(ends.1)));
        }
        from = from.max(right);
        if from >= ends.1 {
            return parts;
        }
    }
    parts.push((from, ends.1));
    parts
}

/// True for ideographs and the like: lines go through them.
pub fn is_ideograph(c: char) -> bool {
    matches!(c, '\u{1100}'..='\u{11ff}' | '\u{2e80}'..='\u{a4cf}' | '\u{ac00}'..='\u{d7ff}'
        | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}' | '\u{20000}'..='\u{3ffff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaps_cut_a_line() {
        let parts = |gaps: &[(f32, f32)]| between(gaps, (0.0, 10.0));
        assert_eq!(parts(&[]), [(0.0, 10.0)]);
        assert_eq!(
            parts(&[(2.0, 3.0), (5.0, 7.0)]),
            [(0.0, 2.0), (3.0, 5.0), (7.0, 10.0)]
        );
        // Gaps that overlap, one inside another, and at the ends.
        assert_eq!(
            parts(&[(2.0, 6.0), (3.0, 4.0), (5.0, 7.0)]),
            [(0.0, 2.0), (7.0, 10.0)]
        );
        assert_eq!(parts(&[(-1.0, 2.0), (9.0, 12.0)]), [(2.0, 9.0)]);
        assert_eq!(parts(&[(-1.0, 12.0)]), []);
    }
}
