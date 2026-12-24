//! Itemization: splitting text into runs that one font can render.
//!
//! The unit of font assignment is the extended grapheme cluster (UAX #29,
//! <https://www.unicode.org/reports/tr29/#Grapheme_Cluster_Boundaries>),
//! so combining marks and variation selectors stay with their base
//! character. A font covers a cluster if it has glyphs for all its
//! characters as written, or for all characters of its NFC or NFD form: the
//! shaper composes and decomposes characters to use the glyphs that a font
//! has (`HarfBuzz` normalization), and Blink keeps a font when shaping finds
//! glyphs. For each cluster the fonts are tried in this order:
//!
//! 1. the fonts of the query's families that cover the whole cluster (for
//!    a family of web fonts, the faces of its composite font; a face
//!    that is not loaded and whose `unicode-range` contains the base
//!    character is requested, and the search goes on);
//! 2. system fallback fonts (for each character the first family font
//!    lacks) that cover the whole cluster;
//! 3. the query's fonts, then the system fallback font, that cover the base
//!    character;
//! 4. the first font of the query (the text renders with `.notdef`).
//!
//! On macOS, emoji take the emoji font before step 1 (with U+FE0F) or before
//! step 2, and dingbats take Zapf Dingbats before step 2. The default font
//! (Times) comes before step 2 too, and the order of step 2 depends on the
//! first font.
//!
//! Whitespace, control characters and default-ignorable characters stay in
//! the current run if its font covers them.

use std::collections::HashMap;
use std::ops::Range;

use unicode_normalization::{UnicodeNormalization, is_nfc, is_nfd};
use unicode_segmentation::UnicodeSegmentation;

use crate::FontId;
use crate::context::{FontContext, fallback_language};
use crate::query::{FamilyName, FontQuery};
use crate::web::FamilySlot;

/// A range of text with the font to render it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontRun {
    /// Byte range in the itemized text.
    pub range: Range<usize>,
    /// The font for this range.
    pub font: FontId,
}

impl FontContext {
    /// Splits `text` into runs, each with a font that has glyphs for its
    /// characters. The runs cover the whole text in order. Empty text gives
    /// no runs.
    pub fn itemize(&mut self, text: &str, query: &FontQuery<'_>) -> Vec<FontRun> {
        if text.is_empty() {
            return Vec::new();
        }
        let slots = self.family_slots(query);
        let fonts: Vec<FontId> = slots
            .iter()
            .filter_map(|slot| match slot {
                FamilySlot::Font(font) => Some(*font),
                FamilySlot::Pending(_) => None,
            })
            .collect();
        let primary = match fonts.first() {
            Some(font) => *font,
            None => self.default_font(query),
        };
        // Common case: ASCII text in the first font, which covers it.
        if text.is_ascii()
            && slots.first() == Some(&FamilySlot::Font(primary))
            && self
                .instance(primary)
                .and_then(|i| i.face.as_ref())
                .is_some_and(|face| face.covers_ascii(text))
        {
            return vec![FontRun {
                range: 0..text.len(),
                font: primary,
            }];
        }
        let fonts = if fonts.is_empty() {
            vec![primary]
        } else {
            fonts
        };
        let language = fallback_language(query);

        let mut runs: Vec<FontRun> = Vec::new();
        // The family fonts that cover a cluster, per distinct cluster: the
        // result depends only on the cluster while `slots` is fixed, and a
        // text with many faces and many equal clusters would repeat the
        // walk over all faces. The cache lives for one call, so a face that
        // loads later is seen by the next layout.
        let mut slot_cache: HashMap<&str, Option<FontId>> = HashMap::new();
        for (start, cluster) in text.grapheme_indices(true) {
            let previous = runs.last().map(|run| run.font);
            let font = match previous {
                // A space after an emoji has the width of a space in the
                // text's font.
                Some(font)
                    if is_neutral(cluster)
                        && !self.has_pictures(font)
                        && self.covers_cluster(font, cluster) =>
                {
                    font
                }
                _ => {
                    // Asked before the family fonts only for a cluster with
                    // U+FE0F.
                    let selected = cluster.contains('\u{FE0F}');
                    let mut chosen = None;
                    if selected {
                        chosen = self.symbol_font(cluster, query);
                    }
                    if chosen.is_none() {
                        chosen = *slot_cache
                            .entry(cluster)
                            .or_insert_with(|| self.family_font_for_cluster(cluster, &slots));
                    }
                    if chosen.is_none() && !selected {
                        chosen = self.symbol_font(cluster, query);
                    }
                    match chosen {
                        Some(font) => font,
                        None => self.fallback_for_cluster(cluster, &fonts, &language, query),
                    }
                }
            };
            push_run(&mut runs, start..start + cluster.len(), font);
        }
        runs
    }

    /// The font of macOS that Chrome takes for a symbol before the fallback
    /// order: the emoji font for a cluster with the variation selector U+FE0F
    /// (also before the family fonts, so the caller asks first) and for one
    /// whose base is an emoji by default, and Zapf Dingbats for dingbats.
    fn symbol_font(&mut self, cluster: &str, query: &FontQuery<'_>) -> Option<FontId> {
        if !self.mac_rules() || cluster.is_ascii() {
            return None;
        }
        let base = cluster.chars().next()?;
        let selected = cluster.contains('\u{FE0F}');
        let family = if selected || (is_emoji_by_default(base) && !cluster.contains('\u{FE0E}')) {
            EMOJI_FAMILY
        } else if ('\u{2701}'..='\u{27BE}').contains(&base) {
            DINGBATS_FAMILY
        } else {
            return None;
        };
        self.family_font(FamilyName::Named(family), query)
            .filter(|font| self.covers_cluster(*font, cluster))
    }

    /// Step 1: the first family font that covers the cluster. Requests the
    /// pending web faces that it passes.
    fn family_font_for_cluster(&mut self, cluster: &str, slots: &[FamilySlot]) -> Option<FontId> {
        let base = cluster.chars().find(|c| !is_ignorable(*c));
        for slot in slots {
            match *slot {
                FamilySlot::Font(font) if self.covers_cluster(font, cluster) => return Some(font),
                FamilySlot::Pending(face) => {
                    if let Some(base) = base {
                        self.request_web_face_for(face, base);
                    }
                }
                FamilySlot::Font(_) => {}
            }
        }
        None
    }

    /// Steps 2 to 4: the font for a cluster that no family font covers.
    fn fallback_for_cluster(
        &mut self,
        cluster: &str,
        fonts: &[FontId],
        language: &str,
        query: &FontQuery<'_>,
    ) -> FontId {
        let primary = fonts[0];
        let base = cluster.chars().find(|c| !is_ignorable(*c));
        let Some(base) = base else {
            return primary;
        };
        // Chrome on macOS takes the default font (Times) before the fallback.
        if self.mac_rules() {
            let default = self.default_font(query);
            if self.covers_cluster(default, cluster) {
                return default;
            }
        }
        // System fallback, asked for each character that the first font
        // lacks (the base first).
        let mut base_fallback = None;
        let order = self.fallback_base(primary, query);
        // Each fallback font is checked against the cluster once, so long
        // clusters (many combining marks) cost linear time.
        let mut checked: Vec<FontId> = Vec::new();
        for c in cluster.chars().filter(|c| !is_ignorable(*c)) {
            if self.has_glyph(primary, c) {
                continue;
            }
            if let Some(font) = self.fallback_font(c, (language, order), query) {
                if !checked.contains(&font) {
                    if self.covers_cluster(font, cluster) {
                        return font;
                    }
                    checked.push(font);
                }
                if c == base {
                    base_fallback = Some(font);
                }
            }
        }
        if let Some(font) = fonts.iter().find(|f| self.has_glyph(**f, base)) {
            return *font;
        }
        base_fallback.unwrap_or(primary)
    }

    /// True if `font` has glyphs for all characters of the grapheme cluster
    /// `cluster` that need one, as written or after normalization.
    pub fn covers_cluster(&self, font: FontId, cluster: &str) -> bool {
        cluster_covered(cluster, |c| self.has_glyph(font, c))
    }
}

/// Adds a cluster to the last run if it has the same font.
fn push_run(runs: &mut Vec<FontRun>, range: Range<usize>, font: FontId) {
    match runs.last_mut() {
        Some(run) if run.font == font => run.range.end = range.end,
        _ => runs.push(FontRun { range, font }),
    }
}

/// The emoji font of macOS.
const EMOJI_FAMILY: &str = "Apple Color Emoji";

/// The font of macOS for the block Dingbats. Chrome 159 takes all of its
/// characters that are not emoji from it (measured by their widths).
const DINGBATS_FAMILY: &str = "Zapf Dingbats";

/// True for characters that are emoji without a variation selector
/// (`Emoji_Presentation`, <https://www.unicode.org/reports/tr51/>). From
/// U+1F000 the ranges are wider: the emoji font covers few other characters
/// there, and no other font of macOS has them. U+26F9, U+270C and U+270D do
/// not have the property, but Chrome on macOS shows them as emoji.
fn is_emoji_by_default(c: char) -> bool {
    matches!(
        u32::from(c),
        0x231A..=0x231B
            | 0x23E9..=0x23EC
            | 0x23F0
            | 0x23F3
            | 0x25FD..=0x25FE
            | 0x2614..=0x2615
            | 0x2648..=0x2653
            | 0x267F
            | 0x2693
            | 0x26A1
            | 0x26AA..=0x26AB
            | 0x26BD..=0x26BE
            | 0x26C4..=0x26C5
            | 0x26CE
            | 0x26D4
            | 0x26EA
            | 0x26F2..=0x26F3
            | 0x26F5
            | 0x26F9..=0x26FA
            | 0x26FD
            | 0x2705
            | 0x270A..=0x270D
            | 0x2728
            | 0x274C
            | 0x274E
            | 0x2753..=0x2755
            | 0x2757
            | 0x2795..=0x2797
            | 0x27B0
            | 0x27BF
            | 0x2B1B..=0x2B1C
            | 0x2B50
            | 0x2B55
            | 0x1F004
            | 0x1F0CF
            | 0x1F18E
            | 0x1F191..=0x1F19A
            | 0x1F1E6..=0x1F202
            | 0x1F21A
            | 0x1F22F
            | 0x1F232..=0x1F23A
            | 0x1F250..=0x1F251
            | 0x1F300..=0x1F64F
            | 0x1F680..=0x1F6FF
            | 0x1F7E0..=0x1F7FF
            | 0x1F900..=0x1FAFF
    )
}

/// True if `has_glyph` holds for all characters of `cluster` that need a
/// glyph, either as written or in the NFC or NFD form of the cluster.
///
/// Examples: `e` + U+0301 is covered by a font with `é` but without the
/// combining acute accent (NFC); `≉` by a font with `≈` and U+0338 (NFD).
fn cluster_covered(cluster: &str, has_glyph: impl Fn(char) -> bool) -> bool {
    // Normalization is skipped for unusually long clusters (hundreds of
    // combining marks), which only occur in hostile or broken text.
    const MAX_NORMALIZED_LEN: usize = 64;
    let covers = |c: char| is_ignorable(c) || has_glyph(c);
    cluster.chars().all(covers)
        || (!cluster.is_ascii()
            && cluster.len() <= MAX_NORMALIZED_LEN
            // A form equal to the written one was checked already.
            && ((!is_nfc(cluster) && cluster.nfc().all(covers))
                || (!is_nfd(cluster) && cluster.nfd().all(covers))))
}

/// True for clusters that can join any run: whitespace and characters that
/// are not rendered.
fn is_neutral(cluster: &str) -> bool {
    cluster
        .chars()
        .all(|c| c.is_whitespace() || is_ignorable(c))
}

/// Control characters and Unicode default-ignorable code points
/// (`Default_Ignorable_Code_Point` in
/// <https://www.unicode.org/Public/UCD/latest/ucd/DerivedCoreProperties.txt>).
/// They do not need a glyph: shaping hides them, or layout handles them.
fn is_ignorable(c: char) -> bool {
    c.is_control()
        || matches!(
            c as u32,
            0x00AD
                | 0x034F
                | 0x061C
                | 0x115F..=0x1160
                | 0x17B4..=0x17B5
                | 0x180B..=0x180F
                | 0x200B..=0x200F
                | 0x202A..=0x202E
                | 0x2060..=0x206F
                | 0x3164
                | 0xFE00..=0xFE0F
                | 0xFEFF
                | 0xFFA0
                | 0xFFF0..=0xFFF8
                | 0x1BCA0..=0x1BCA3
                | 0x1D173..=0x1D17A
                | 0xE0000..=0xE0FFF
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignorable_characters() {
        assert!(is_ignorable('\n'));
        assert!(is_ignorable('\u{200D}'));
        assert!(is_ignorable('\u{FE0F}'));
        assert!(!is_ignorable('a'));
        assert!(!is_ignorable(' '));
    }

    #[test]
    fn coverage_after_normalization() {
        // A font with `é` but without the combining acute accent.
        let precomposed = |c: char| matches!(c, 'e' | 'é');
        assert!(cluster_covered("e\u{0301}", precomposed));
        assert!(cluster_covered("é", precomposed));
        // A font with `≈` and U+0338 but without `≉`.
        let decomposed = |c: char| matches!(c, '≈' | '\u{0338}');
        assert!(cluster_covered("≉", decomposed));
        // Neither form is complete.
        let base_only = |c: char| c == 'e';
        assert!(!cluster_covered("e\u{0301}", base_only));
        assert!(!cluster_covered("é", base_only));
        // Ignorable characters need no glyph in any form.
        assert!(cluster_covered("e\u{200D}", base_only));
    }

    #[test]
    fn neutral_clusters() {
        assert!(is_neutral(" "));
        assert!(is_neutral("\u{00A0}"));
        assert!(is_neutral("\r\n"));
        assert!(!is_neutral("a"));
    }
}
