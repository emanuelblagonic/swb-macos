//! Font faces: their descriptions (from a font source) and the parsed data
//! that shaping, metrics and rasterization need.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use harfrust::ShaperData;
use skrifa::charmap::MappingIndex;
use skrifa::raw::TableProvider;
use skrifa::string::StringId;
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};

use crate::color_bitmap::{self, ColorBitmaps};
use crate::error::TextError;
use crate::matching::FaceStyle;
use crate::metrics::{self, FontMetrics};
use crate::shape::Feature;
use crate::system_ui::SizeAdaptation;

/// A face as a font source describes it, before its file is parsed.
#[derive(Clone, Debug)]
pub(crate) struct FaceDesc {
    pub(crate) path: PathBuf,
    pub(crate) index: u32,
    /// The family name under which the source found the face.
    pub(crate) family: String,
    pub(crate) style: FaceStyle,
    /// CSS weight range: the `wght` axis range for variable fonts, a single
    /// value otherwise. `None` if unknown until the file is parsed (variable
    /// fonts in fontconfig).
    pub(crate) weight: Option<(f32, f32)>,
    /// CSS stretch percentage.
    pub(crate) stretch: f32,
    /// True if the system calls the face bold. `None` if it does not say so:
    /// web fonts, and the fonts of Linux. It decides where a synthetic bold
    /// is added ([`crate::matching::synthesize_bold`]).
    pub(crate) system_bold: Option<bool>,
    /// The file contents, if the source already read them.
    pub(crate) data: Option<Arc<[u8]>>,
}

/// A family and its faces, as a font source returns it.
#[derive(Clone, Debug)]
pub(crate) struct FamilyDesc {
    pub(crate) name: String,
    pub(crate) faces: Vec<FaceDesc>,
}

/// The range of a variation axis in user units. `min <= max` always holds.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct AxisRange {
    pub(crate) min: f32,
    pub(crate) max: f32,
}

impl AxisRange {
    /// The range of an `fvar` axis record, extended to include the default
    /// value, as `HarfBuzz` does. A malformed record with min > max gives a
    /// valid range (only the default if both are on the wrong side), so
    /// `f32::clamp` with the range cannot panic.
    fn new(min: f32, default: f32, max: f32) -> AxisRange {
        AxisRange {
            min: min.min(default),
            max: max.max(default),
        }
    }
}

/// The range of the axis `tag` of a variable font.
pub(crate) fn axis_range(font: &FontRef<'_>, tag: [u8; 4]) -> Option<AxisRange> {
    font.axes()
        .get_by_tag(Tag::new(&tag))
        .map(|axis| AxisRange::new(axis.min_value(), axis.default_value(), axis.max_value()))
}

/// The range of the `wght` axis of a variable font.
fn wght_range(font: &FontRef<'_>) -> Option<AxisRange> {
    axis_range(font, *b"wght")
}

/// Removes the spaces and lowercases ASCII letters: how `local()` compares
/// names. Measured in Chromium 148 with fontconfig: `Liberation Sans`,
/// `liberationsans` and `L i b e r a t i o n S a n s` are the same name.
pub(crate) fn normalize_local_name(name: &str) -> String {
    name.chars()
        .filter(|&c| c != ' ')
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// The names that `local()` can match for a face: its full name and its
/// PostScript name, normalized by [`normalize_local_name`].
pub(crate) fn local_names(font: &FontRef<'_>) -> Vec<String> {
    [StringId::FULL_NAME, StringId::POSTSCRIPT_NAME]
        .into_iter()
        .filter_map(|id| font.localized_strings(id).english_or_first())
        .map(|name| normalize_local_name(&name.to_string()))
        .filter(|name| !name.is_empty())
        .collect()
}

/// A parsed face. The font data is shared; `FontRef`s are created on demand
/// because they borrow the data.
pub(crate) struct LoadedFace {
    data: Arc<[u8]>,
    index: u32,
    mapping: MappingIndex,
    pub(crate) shaper: ShaperData,
    pub(crate) units_per_em: u16,
    /// The weight of the default instance (OS/2 `usWeightClass`).
    pub(crate) weight: f32,
    /// Bit `n` is set if the face maps ASCII character `n`. Control
    /// characters count as mapped.
    ascii: u128,
    pub(crate) wght: Option<AxisRange>,
    /// The range of the `wdth` axis.
    pub(crate) wdth: Option<AxisRange>,
    /// The range of the `slnt` axis.
    pub(crate) slnt: Option<AxisRange>,
    /// The range of the `ital` axis.
    pub(crate) ital: Option<AxisRange>,
    /// The font data says that the face is italic or oblique.
    pub(crate) slanted: bool,
    /// The face has color glyph tables (COLR, CBDT or sbix).
    pub(crate) has_color: bool,
    /// See [`FontMetrics::taller_ascent`].
    pub(crate) taller_ascent: bool,
    /// For a web font face: the code points of its `unicode-range`, as
    /// sorted, disjoint inclusive ranges. The face covers only these.
    range: Option<Arc<[(u32, u32)]>>,
    /// For a system font that changes with the font size (macOS).
    pub(crate) adaptation: Option<SizeAdaptation>,
    /// The pictures of the emoji font of macOS. Their table is not in `data`.
    pub(crate) bitmaps: Option<ColorBitmaps>,
    /// For a web font face: `size-adjust` as a ratio. It scales the font
    /// size for shaping, metrics and rasterization.
    pub(crate) size_adjust: f32,
    /// True for a web font face (`@font-face`), false for a face of a font
    /// source (the system's fonts, the bundled ones).
    pub(crate) web: bool,
    /// For a web font face: `ascent-override`, `descent-override` and
    /// `line-gap-override` as ratios of the adjusted font size.
    pub(crate) metric_overrides: MetricOverrides,
    /// For a web font face: `font-variation-settings` of the `@font-face`
    /// rule, applied before the property's.
    pub(crate) variation_settings: Arc<[([u8; 4], f32)]>,
    /// For a web font face: `font-feature-settings` of the `@font-face`
    /// rule, applied before the property's.
    pub(crate) features: Arc<[Feature]>,
}

/// The metric descriptors of a web font face, as ratios of the used font
/// size; `None` keeps the font's own value.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct MetricOverrides {
    pub(crate) ascent: Option<f32>,
    pub(crate) descent: Option<f32>,
    pub(crate) line_gap: Option<f32>,
}

impl MetricOverrides {
    /// Replaces the ascent, descent and line gap of `metrics` (for a font
    /// size of `size` pixels, after `size-adjust`) with the overrides.
    pub(crate) fn apply(&self, metrics: &mut FontMetrics, size: f32) {
        if let Some(ratio) = self.ascent {
            metrics.ascent = ratio * size;
        }
        if let Some(ratio) = self.descent {
            metrics.descent = ratio * size;
        }
        if let Some(ratio) = self.line_gap {
            metrics.line_gap = ratio * size;
        }
    }
}

impl LoadedFace {
    /// Parses face `index` of `data`.
    pub(crate) fn new(path: &Path, data: &Arc<[u8]>, index: u32) -> Result<Self, TextError> {
        let invalid = |reason: String| TextError::InvalidFont {
            path: path.to_owned(),
            index,
            reason,
        };
        let font = FontRef::from_index(data, index).map_err(|e| invalid(e.to_string()))?;
        let units_per_em = font
            .head()
            .map_err(|e| invalid(format!("head table: {e}")))?
            .units_per_em();
        if !(16..=16384).contains(&units_per_em) {
            return Err(invalid(format!("bad unitsPerEm {units_per_em}")));
        }
        let mapping = MappingIndex::new(&font);
        let charmap = mapping.charmap(&font);
        if !charmap.has_map() {
            return Err(invalid("no usable cmap subtable".to_owned()));
        }
        let mut ascii = 0u128;
        for c in 0u8..128 {
            if c < 0x20 || c == 0x7f || charmap.map(c).is_some() {
                ascii |= 1 << c;
            }
        }
        let wght = wght_range(&font);
        let attributes = font.attributes();
        let has_color = [b"COLR", b"CBDT", b"sbix"]
            .iter()
            .any(|tag| font.table_data(Tag::new(tag)).is_some());
        let shaper = ShaperData::new(&font);
        Ok(LoadedFace {
            data: data.clone(),
            index,
            mapping,
            shaper,
            units_per_em,
            weight: attributes.weight.value(),
            ascii,
            wght,
            wdth: axis_range(&font, *b"wdth"),
            slnt: axis_range(&font, *b"slnt"),
            ital: axis_range(&font, *b"ital"),
            slanted: attributes.style != skrifa::attribute::Style::Normal,
            has_color,
            taller_ascent: metrics::has_taller_ascent(&font),
            range: None,
            adaptation: None,
            bitmaps: None,
            size_adjust: 1.0,
            web: false,
            metric_overrides: MetricOverrides::default(),
            variation_settings: Arc::from([]),
            features: Arc::from([]),
        })
    }

    /// The data of the font file.
    pub(crate) fn shared_data(&self) -> Arc<[u8]> {
        self.data.clone()
    }

    /// Restricts the face to the code points of `range` (sorted, disjoint
    /// inclusive ranges): a web font face with a `unicode-range`.
    pub(crate) fn set_unicode_range(&mut self, range: Arc<[(u32, u32)]>) {
        for c in 0u32..128 {
            if !ranges_contain(&range, c) {
                self.ascii &= !(1 << c);
            }
        }
        self.range = Some(range);
    }

    /// True if the face's `unicode-range` (if any) contains `c`.
    pub(crate) fn in_range(&self, c: char) -> bool {
        self.range
            .as_ref()
            .is_none_or(|range| ranges_contain(range, u32::from(c)))
    }

    /// The size for the metrics of the face at a font size of `size` px:
    /// another one only for the emoji font of macOS
    /// ([`crate::color_bitmap`]), whose rule is for device pixels.
    pub(crate) fn metrics_size(&self, size: f32) -> f32 {
        if self.bitmaps.is_some() {
            color_bitmap::used_size(size)
        } else {
            size
        }
    }

    /// The size for the advances of the face, as [`LoadedFace::metrics_size`].
    pub(crate) fn advance_size(&self, size: f32) -> f32 {
        if self.bitmaps.is_some() {
            color_bitmap::side(size)
        } else {
            size
        }
    }

    /// A reference to the parsed font. `new` already checked that the data
    /// parses, so `None` does not happen in practice; callers treat it as a
    /// font without glyphs.
    pub(crate) fn font(&self) -> Option<FontRef<'_>> {
        FontRef::from_index(&self.data, self.index).ok()
    }

    /// The nominal glyph for `c`.
    pub(crate) fn glyph(&self, c: char) -> Option<GlyphId> {
        let font = self.font()?;
        self.mapping.charmap(&font).map(c)
    }

    /// True if the face has a glyph for `c`.
    pub(crate) fn covers(&self, c: char) -> bool {
        let code = c as u32;
        if code < 128 {
            return self.ascii & (1 << code) != 0;
        }
        self.in_range(c) && self.glyph(c).is_some()
    }

    /// True if the face has glyphs for all non-control ASCII characters of
    /// `text`. `text` must be ASCII.
    pub(crate) fn covers_ascii(&self, text: &str) -> bool {
        text.bytes().all(|b| b < 128 && self.ascii & (1 << b) != 0)
    }
}

/// True if the sorted, disjoint inclusive ranges contain `c`.
pub(crate) fn ranges_contain(ranges: &[(u32, u32)], c: u32) -> bool {
    let i = ranges.partition_point(|&(_, end)| end < c);
    ranges.get(i).is_some_and(|&(start, _)| start <= c)
}

/// Sorts and merges inclusive ranges (overlapping or adjacent ones).
pub(crate) fn normalize_ranges(mut ranges: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    ranges.retain(|&(start, end)| start <= end);
    ranges.sort_unstable();
    let mut out: Vec<(u32, u32)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        match out.last_mut() {
            Some(last) if start <= last.1.saturating_add(1) => last.1 = last.1.max(end),
            _ => out.push((start, end)),
        }
    }
    out
}

/// Largest `cmap` table that [`read_cmap_table`] accepts.
const MAX_CMAP_LEN: u32 = 16 << 20;

/// Reads only the `cmap` table of face `index` of a font file. System
/// fallback uses this to test character coverage without reading whole
/// files.
pub(crate) fn read_cmap_table(path: &Path, index: u32) -> Option<Vec<u8>> {
    let mut file = std::fs::File::open(path).ok()?;
    let directory = TableDirectory::read(&mut file, index)?;
    let record = directory.record(*b"cmap")?;
    if record.len > MAX_CMAP_LEN {
        return None;
    }
    record.read(&mut file)
}

fn be32(bytes: &[u8]) -> u32 {
    bytes
        .get(..4)
        .map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// The table directory of one face of a font file, read without the rest
/// of the file
/// (<https://learn.microsoft.com/en-us/typography/opentype/spec/otff#table-directory>).
pub(crate) struct TableDirectory {
    /// The table records as in the file, 16 bytes each.
    records: Vec<u8>,
}

/// One record of a [`TableDirectory`].
#[derive(Copy, Clone)]
pub(crate) struct TableRecord {
    pub(crate) offset: u32,
    pub(crate) len: u32,
}

impl TableDirectory {
    /// Reads the collection header (if there is one) and the table
    /// directory of face `index`.
    pub(crate) fn read(file: &mut std::fs::File, index: u32) -> Option<Self> {
        use std::io::{Read, Seek, SeekFrom};

        let mut header = [0u8; 12];
        file.seek(SeekFrom::Start(0)).ok()?;
        file.read_exact(&mut header).ok()?;
        let mut face_offset = 0u64;
        if &header[..4] == b"ttcf" {
            if index >= be32(&header[8..]) {
                return None;
            }
            let mut offset = [0u8; 4];
            file.seek(SeekFrom::Start(12 + 4 * u64::from(index))).ok()?;
            file.read_exact(&mut offset).ok()?;
            face_offset = u64::from(be32(&offset));
            file.seek(SeekFrom::Start(face_offset)).ok()?;
            file.read_exact(&mut header).ok()?;
        } else if index != 0 {
            return None;
        }
        let num_tables = usize::from(u16::from_be_bytes([header[4], header[5]]));
        let mut records = vec![0u8; 16 * num_tables];
        file.seek(SeekFrom::Start(face_offset + 12)).ok()?;
        file.read_exact(&mut records).ok()?;
        Some(TableDirectory { records })
    }

    /// All records with their tags.
    pub(crate) fn iter(&self) -> impl Iterator<Item = ([u8; 4], TableRecord)> + '_ {
        self.records.as_chunks::<16>().0.iter().map(|r| {
            (
                [r[0], r[1], r[2], r[3]],
                TableRecord {
                    offset: be32(&r[8..]),
                    len: be32(&r[12..]),
                },
            )
        })
    }

    /// The first record with the tag `tag`.
    pub(crate) fn record(&self, tag: [u8; 4]) -> Option<TableRecord> {
        self.iter().find(|r| r.0 == tag).map(|r| r.1)
    }
}

impl TableRecord {
    /// Reads the table. The caller checks `len` first: this allocates it.
    pub(crate) fn read(self, file: &mut std::fs::File) -> Option<Vec<u8>> {
        use std::io::{Read, Seek, SeekFrom};

        let mut table = vec![0u8; self.len as usize];
        file.seek(SeekFrom::Start(u64::from(self.offset))).ok()?;
        file.read_exact(&mut table).ok()?;
        Some(table)
    }
}

/// True if a `cmap` table (from [`read_cmap_table`]) maps `c` to a glyph
/// other than `.notdef`. Uses the same subtable choice as shaping. Unlike
/// [`LoadedFace::covers`], it does not look up U+0000..U+00FF in the
/// U+F000 range of symbol fonts, so symbol fonts are not fallback fonts for
/// those characters.
pub(crate) fn cmap_covers(table: &[u8], c: char) -> bool {
    use skrifa::raw::{FontData, FontRead, tables::cmap::Cmap};

    Cmap::read(FontData::new(table))
        .ok()
        .and_then(|cmap| cmap.best_subtable())
        .and_then(|(_, _, subtable)| subtable.map_codepoint(c))
        .is_some_and(|glyph| glyph != GlyphId::NOTDEF)
}

/// Reads a whole font file.
pub(crate) fn read_font_file(path: &Path) -> Result<Arc<[u8]>, TextError> {
    std::fs::read(path)
        .map(Arc::from)
        .map_err(|source| TextError::Io {
            path: path.to_owned(),
            source,
        })
}

/// Describes every face in a font file. Returns the family names of each
/// face (typographic family first, then the legacy family name) with its
/// description. Faces that do not parse are skipped with a warning.
pub(crate) fn describe_file(path: &Path, data: &Arc<[u8]>) -> Vec<(Vec<String>, FaceDesc)> {
    let count = match skrifa::raw::FileRef::new(data) {
        Ok(skrifa::raw::FileRef::Font(_)) => 1,
        Ok(skrifa::raw::FileRef::Collection(collection)) => collection.len(),
        Err(e) => {
            log::warn!("skipping font {}: {e}", path.display());
            return Vec::new();
        }
    };
    (0..count)
        .filter_map(|index| describe_face(path, data, index))
        .collect()
}

fn describe_face(path: &Path, data: &Arc<[u8]>, index: u32) -> Option<(Vec<String>, FaceDesc)> {
    let font = match FontRef::from_index(data, index) {
        Ok(font) => font,
        Err(e) => {
            log::warn!("skipping font {} face {index}: {e}", path.display());
            return None;
        }
    };
    let (names, mut desc) = describe_font(path, &font, index)?;
    desc.data = Some(data.clone());
    Some((names, desc))
}

/// Describes one parsed face, without its data: its family names (as
/// [`describe_file`]) and its description. Needs only the tables `name`,
/// `OS/2`, `head` and `fvar`. `None` (with a warning) without a family name.
pub(crate) fn describe_font(
    path: &Path,
    font: &FontRef<'_>,
    index: u32,
) -> Option<(Vec<String>, FaceDesc)> {
    let mut names = Vec::new();
    for id in [StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME] {
        if let Some(name) = font.localized_strings(id).english_or_first() {
            let name = name.to_string();
            if !name.is_empty() && !names.iter().any(|n: &String| n.eq_ignore_ascii_case(&name)) {
                names.push(name);
            }
        }
    }
    let Some(family) = names.first().cloned() else {
        log::warn!(
            "skipping font {} face {index}: no family name",
            path.display()
        );
        return None;
    };
    let attributes = font.attributes();
    let style = match attributes.style {
        skrifa::attribute::Style::Normal => FaceStyle::Normal,
        skrifa::attribute::Style::Italic => FaceStyle::Italic,
        skrifa::attribute::Style::Oblique(_) => FaceStyle::Oblique,
    };
    let weight = attributes.weight.value();
    let weight = wght_range(font).map_or((weight, weight), |axis| (axis.min, axis.max));
    let desc = FaceDesc {
        path: path.to_owned(),
        index,
        family,
        style,
        weight: Some(weight),
        stretch: attributes.stretch.percentage(),
        system_bold: None,
        data: None,
    };
    Some((names, desc))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/fonts")
            .join(name)
    }

    #[test]
    fn cmap_probe_reads_coverage() {
        let table = read_cmap_table(&fixture("LiberationSans-Regular.ttf"), 0).unwrap();
        assert!(cmap_covers(&table, 'A'));
        assert!(cmap_covers(&table, 'Ж'));
        assert!(!cmap_covers(&table, '☃'));
        let table = read_cmap_table(&fixture("DejaVuSans.ttf"), 0).unwrap();
        assert!(cmap_covers(&table, '☃'));
        // A plain font file has only face 0.
        assert!(read_cmap_table(&fixture("DejaVuSans.ttf"), 1).is_none());
        assert!(read_cmap_table(&fixture("missing.ttf"), 0).is_none());
    }

    /// A `cmap` table with one format 4 subtable (Windows, Unicode BMP)
    /// that maps U+0041 to glyph 0 and U+0042 to glyph 1.
    fn cmap_with_notdef_mapping() -> Vec<u8> {
        let header = [0, 1, 3, 1, 0, 12];
        // Format 4, length 32, two segments: 0x41..=0x42 with idDelta
        // 0xFFBF (0x41 + 0xFFBF = 0 modulo 2^16), and the final 0xFFFF
        // segment.
        let subtable = [
            4, 32, 0, 4, 4, 1, 0, 0x42, 0xFFFF, 0, 0x41, 0xFFFF, 0xFFBF, 1, 0, 0,
        ];
        header
            .iter()
            .chain(&subtable)
            .flat_map(|word: &u16| word.to_be_bytes())
            .collect()
    }

    #[test]
    fn cmap_probe_ignores_notdef_mappings() {
        let table = cmap_with_notdef_mapping();
        assert!(!cmap_covers(&table, 'A'));
        assert!(cmap_covers(&table, 'B'));
        assert!(!cmap_covers(&table, 'C'));
    }

    #[test]
    fn describes_faces() {
        let path = fixture("LiberationSerif-BoldItalic.ttf");
        let data = read_font_file(&path).unwrap();
        let faces = describe_file(&path, &data);
        assert_eq!(faces.len(), 1);
        let (names, desc) = &faces[0];
        assert_eq!(names, &vec!["Liberation Serif".to_owned()]);
        assert_eq!(desc.weight, Some((700.0, 700.0)));
        assert_eq!(desc.style, FaceStyle::Italic);
        assert_eq!(desc.stretch, 100.0);
    }

    #[test]
    fn malformed_axis_ranges_are_valid() {
        assert_eq!(
            AxisRange::new(900.0, 400.0, 100.0),
            AxisRange {
                min: 400.0,
                max: 400.0
            }
        );
        assert_eq!(
            AxisRange::new(100.0, 950.0, 900.0),
            AxisRange {
                min: 100.0,
                max: 950.0
            }
        );
        assert_eq!(
            AxisRange::new(100.0, 400.0, 900.0),
            AxisRange {
                min: 100.0,
                max: 900.0
            }
        );
    }

    #[test]
    fn unicode_ranges() {
        let ranges = normalize_ranges(vec![(0x400, 0x4FF), (0, 0x7F), (0x50, 0x90), (0x91, 0x91)]);
        assert_eq!(ranges, vec![(0, 0x91), (0x400, 0x4FF)]);
        assert!(ranges_contain(&ranges, 0));
        assert!(ranges_contain(&ranges, 0x91));
        assert!(!ranges_contain(&ranges, 0x92));
        assert!(ranges_contain(&ranges, 0x4FF));
        assert!(!ranges_contain(&ranges, 0x500));
        assert!(!ranges_contain(&[], 0));
        let path = fixture("DejaVuSans.ttf");
        let data = read_font_file(&path).unwrap();
        let mut face = LoadedFace::new(&path, &data, 0).unwrap();
        face.set_unicode_range(Arc::from(vec![(0x41, 0x5A), (0x2600, 0x26FF)]));
        assert!(face.covers('A') && face.covers('\u{2603}'));
        assert!(!face.covers('a') && !face.covers('\u{416}'));
        assert!(face.covers_ascii("AB") && !face.covers_ascii("Ab"));
    }

    #[test]
    fn loaded_face_coverage() {
        let path = fixture("LiberationMono-Regular.ttf");
        let data = read_font_file(&path).unwrap();
        let face = LoadedFace::new(&path, &data, 0).unwrap();
        assert_eq!(face.units_per_em, 2048);
        assert!(face.covers('a') && face.covers('\n') && face.covers('Ω'));
        assert!(!face.covers('☃'));
        assert!(face.covers_ascii("plain text\t"));
        assert!(face.wght.is_none());
        assert!(!face.has_color);
        assert!(LoadedFace::new(&path, &data, 1).is_err());
        let garbage: Arc<[u8]> = Arc::from(&b"not a font"[..]);
        assert!(LoadedFace::new(&path, &garbage, 0).is_err());
    }
}
