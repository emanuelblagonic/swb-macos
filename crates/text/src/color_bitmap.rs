//! The color bitmaps of Apple Color Emoji, the emoji font of macOS.
//!
//! The font stores a PNG picture for each glyph in nine sizes, in the table
//! `sbix` (190 MB). swb leaves that table in the file: it builds a font of
//! the other tables, and reads the picture of a glyph when it is drawn.
//! <https://learn.microsoft.com/en-us/typography/opentype/spec/sbix>
//!
//! Core Text, and so Chrome, draws small emoji larger than the font size
//! ([`used_size`]). The size counts for the metrics and the advances too.
//! Measured in Chrome 159 on macOS 26 at 25 sizes from 8 to 40 px, at one and
//! at two device pixels per CSS px.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::GlyphId;
use crate::face::TableDirectory;

/// Largest table directory entry that is copied; the largest table besides
/// `sbix` has 0.5 MB.
const MAX_TABLE_LEN: u32 = 16 << 20;

/// Largest picture file and largest picture side that are decoded. The
/// pictures of the font have up to 160 pixels.
const MAX_PNG_LEN: usize = 1 << 20;
const MAX_SIDE: u32 = 1024;

/// Most bytes of decoded pictures that are kept.
const CACHE_BUDGET: usize = 32 << 20;

/// Most `dupe` and `flip` records that one glyph follows.
const MAX_REFERENCES: usize = 4;

/// The size, in device pixels, that the emoji font has at a font size of
/// `size` device pixels: a quarter more up to 16, the size itself from 24,
/// linear in between. The metrics use it as it is; advances and pictures use
/// whole pixels ([`side`]).
pub(crate) fn used_size(size: f32) -> f32 {
    if size <= 16.0 {
        size * 1.25
    } else if size < 24.0 {
        20.0 + (size - 16.0) / 2.0
    } else {
        size
    }
}

/// The advance of an emoji and the side of its picture, in device pixels.
pub(crate) fn side(size: f32) -> f32 {
    (used_size(size) + 0.5).floor()
}

/// How far the picture reaches below the baseline, in device pixels
/// (measured at 45 sizes from 8 to 120).
fn below_baseline(size: f32) -> f32 {
    let part = if size < 20.0 { 0.2 } else { 0.125 };
    (used_size(size) * part - 0.5).ceil()
}

/// A color glyph for a font size: a picture and the square that it fills.
#[derive(Clone, Debug)]
pub struct ColorGlyph {
    /// The picture.
    pub picture: Arc<Picture>,
    /// The top edge of the square relative to the baseline (y down), in
    /// device pixels. Its left edge is the pen position.
    pub top: f32,
    /// The side of the square in device pixels.
    pub side: f32,
}

/// A decoded picture.
#[derive(Debug, PartialEq, Eq)]
pub struct Picture {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Premultiplied RGBA, `width * height * 4` bytes.
    pub data: Vec<u8>,
}

/// One size of the pictures.
struct Strike {
    /// Pixels per em.
    ppem: u16,
    /// The offset of the strike in the file.
    offset: u64,
}

/// The pictures of a font file.
pub(crate) struct ColorBitmaps {
    path: PathBuf,
    /// By ascending size.
    strikes: Vec<Strike>,
    glyphs: u16,
}

impl ColorBitmaps {
    /// Opens face `index` of a font file with an `sbix` table: a font of its
    /// other tables, and its pictures. `None` if the face has no such table
    /// or the file is malformed.
    pub(crate) fn open(path: &Path, index: u32) -> Option<(Arc<[u8]>, Self)> {
        let mut file = File::open(path).ok()?;
        let directory = TableDirectory::read(&mut file, index)?;
        let sbix = directory.record(*b"sbix")?;
        let maxp = directory
            .record(*b"maxp")
            .filter(|t| t.len < 1024)?
            .read(&mut file)?;
        let glyphs = u16::from_be_bytes([*maxp.get(4)?, *maxp.get(5)?]);

        let start = u64::from(sbix.offset);
        let count = u32::from_be_bytes(read_at(&mut file, start + 4)?).min(64);
        let mut strikes = Vec::new();
        for i in 0..count {
            let offset = u32::from_be_bytes(read_at(&mut file, start + 8 + 4 * u64::from(i))?);
            let offset = start + u64::from(offset);
            let ppem = u16::from_be_bytes(read_at(&mut file, offset)?);
            strikes.push(Strike { ppem, offset });
        }
        strikes.sort_by_key(|s| s.ppem);
        if strikes.is_empty() {
            return None;
        }
        let data = font_without(&directory, *b"sbix", &mut file)?;
        Some((
            data,
            ColorBitmaps {
                path: path.to_owned(),
                strikes,
                glyphs,
            },
        ))
    }

    /// The smallest strike that is at least `side` pixels large, or the
    /// largest one.
    fn strike(&self, side: f32) -> Option<&Strike> {
        self.strikes
            .iter()
            .find(|s| f32::from(s.ppem) >= side)
            .or(self.strikes.last())
    }

    /// Reads and decodes the picture of a glyph in `strike`.
    fn picture(&self, glyph: GlyphId, strike: &Strike) -> Option<Picture> {
        let mut file = File::open(&self.path).ok()?;
        let mut glyph = u16::try_from(glyph.0).ok()?;
        let mut flipped = false;
        for _ in 0..MAX_REFERENCES {
            if glyph >= self.glyphs {
                return None;
            }
            let at = strike.offset + 4 + 4 * u64::from(glyph);
            let start = u32::from_be_bytes(read_at(&mut file, at)?);
            let end = u32::from_be_bytes(read_at(&mut file, at + 4)?);
            let len = usize::try_from(end.checked_sub(start)?).ok()?;
            if !(8..=MAX_PNG_LEN).contains(&len) {
                return None;
            }
            let mut record = vec![0u8; len];
            file.seek(SeekFrom::Start(strike.offset + u64::from(start)))
                .ok()?;
            file.read_exact(&mut record).ok()?;
            let (header, data) = record.split_at_checked(8)?;
            match header.get(4..)? {
                b"png " => return decode(data, flipped),
                b"dupe" => {}
                b"flip" => flipped = !flipped,
                _ => return None,
            }
            glyph = u16::from_be_bytes([*data.first()?, *data.get(1)?]);
        }
        None
    }
}

fn read_at<const N: usize>(file: &mut File, offset: u64) -> Option<[u8; N]> {
    let mut bytes = [0u8; N];
    file.seek(SeekFrom::Start(offset)).ok()?;
    file.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

/// A font file with the tables of `directory` except `tag`.
fn font_without(directory: &TableDirectory, tag: [u8; 4], file: &mut File) -> Option<Arc<[u8]>> {
    let mut tables = Vec::new();
    for (name, record) in directory.iter() {
        if name != tag && record.len <= MAX_TABLE_LEN {
            tables.push((name, record.read(file)?));
        }
    }
    let count = u16::try_from(tables.len()).ok()?;
    // The version of TrueType outlines. The three search fields after the
    // number of tables are not used.
    let mut font = vec![0, 1, 0, 0];
    font.extend(count.to_be_bytes());
    font.extend([0; 6]);
    let mut offset = 12 + 16 * tables.len();
    for (name, table) in &tables {
        font.extend(name);
        font.extend([0; 4]);
        font.extend(u32::try_from(offset).ok()?.to_be_bytes());
        font.extend(u32::try_from(table.len()).ok()?.to_be_bytes());
        offset += table.len().next_multiple_of(4);
    }
    for (_, table) in &tables {
        font.extend(table);
        font.resize(font.len().next_multiple_of(4), 0);
    }
    Some(Arc::from(font))
}

/// Decodes a PNG picture, mirrored if `flipped`.
fn decode(png: &[u8], flipped: bool) -> Option<Picture> {
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(png), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    reader.limits(limits);
    let mut picture = reader.decode().ok()?.into_rgba8();
    if flipped {
        image::imageops::flip_horizontal_in_place(&mut picture);
    }
    let (width, height) = picture.dimensions();
    let mut data = picture.into_raw();
    for pixel in data.as_chunks_mut::<4>().0 {
        let [r, g, b, a] = *pixel;
        let scale = |v: u8| ((u32::from(v) * u32::from(a) + 127) / 255) as u8;
        *pixel = [scale(r), scale(g), scale(b), a];
    }
    Some(Picture {
        width,
        height,
        data,
    })
}

/// The average of the pixels of `picture` under each pixel of a picture of
/// `side` x `side` pixels. `side` is not larger than the picture.
fn reduce(picture: &Picture, side: u32) -> Picture {
    // One direction at a time: `step` is the distance of neighbours along
    // the reduced direction.
    fn axis(from: &[f32], (len, lines): (usize, usize), columns: bool, to: usize) -> Vec<f32> {
        let mut out = vec![0.0; to * lines * 4];
        let ratio = len as f32 / to as f32;
        for i in 0..to {
            let (start, end) = (i as f32 * ratio, (i + 1) as f32 * ratio);
            for source in start as usize..(end.ceil() as usize).min(len) {
                let weight = (end.min(source as f32 + 1.0) - start.max(source as f32)) / ratio;
                for line in 0..lines {
                    let (s, t) = if columns {
                        (line * len + source, line * to + i)
                    } else {
                        (source * lines + line, i * lines + line)
                    };
                    let source = from.get(s * 4..s * 4 + 4).unwrap_or_default();
                    let target = out.get_mut(t * 4..t * 4 + 4).unwrap_or_default();
                    for (t, s) in target.iter_mut().zip(source) {
                        *t += s * weight;
                    }
                }
            }
        }
        out
    }
    let (w, h, to) = (
        picture.width as usize,
        picture.height as usize,
        side as usize,
    );
    let pixels: Vec<f32> = picture.data.iter().map(|&v| f32::from(v)).collect();
    let rows = axis(&pixels, (w, h), true, to);
    let all = axis(&rows, (h, to), false, to);
    Picture {
        width: side,
        height: side,
        data: all.iter().map(|v| v.round() as u8).collect(),
    }
}

/// The decoded pictures by face, glyph and side in pixels; `None` for glyphs
/// without a picture.
#[derive(Default)]
pub(crate) struct PictureCache {
    entries: HashMap<(usize, GlyphId, u32), Option<Arc<Picture>>>,
    bytes: usize,
}

impl PictureCache {
    /// The picture of `glyph` of face number `face` at a font size of `size`
    /// device pixels. A picture that is larger than its square is reduced
    /// once and kept so.
    pub(crate) fn glyph(
        &mut self,
        bitmaps: &ColorBitmaps,
        face: usize,
        glyph: GlyphId,
        size: f32,
    ) -> Option<ColorGlyph> {
        let side = side(size);
        if side < 1.0 {
            return None;
        }
        let strike = bitmaps.strike(side)?;
        // Larger squares share the largest strike.
        let pixels = (side as u32).min(u32::from(strike.ppem));
        let key = (face, glyph, pixels);
        let picture = if let Some(picture) = self.entries.get(&key) {
            picture.clone()
        } else {
            let picture = bitmaps.picture(glyph, strike).map(|picture| {
                Arc::new(if picture.width.min(picture.height) > pixels {
                    reduce(&picture, pixels)
                } else {
                    picture
                })
            });
            self.insert(key, picture.clone());
            picture
        }?;
        Some(ColorGlyph {
            picture,
            top: below_baseline(size) - side,
            side,
        })
    }

    fn insert(&mut self, key: (usize, GlyphId, u32), picture: Option<Arc<Picture>>) {
        // An entry without a picture counts with the size of its record.
        let bytes = 64 + picture.as_ref().map_or(0, |p| p.data.len());
        if self.bytes + bytes > CACHE_BUDGET {
            self.entries.clear();
            self.bytes = 0;
        }
        self.bytes += bytes;
        self.entries.insert(key, picture);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_emoji_are_larger_than_the_font_size() {
        for (size, used) in [
            (8.0, 10.0),
            (10.5, 13.0),
            (11.5, 14.0),
            (13.0, 16.0),
            (16.0, 20.0),
            (17.0, 21.0),
            (18.0, 21.0),
            (21.0, 23.0),
            (24.0, 24.0),
            (26.667, 27.0),
            (100.0, 100.0),
        ] {
            assert_eq!(side(size), used, "{size}");
        }
        // The metrics do not use the rounded size.
        assert_eq!(used_size(14.0), 17.5);
        for (size, below) in [
            (10.0, 2.0),
            (14.0, 3.0),
            (15.0, 4.0),
            (19.0, 4.0),
            (20.0, 3.0),
            (36.0, 4.0),
            (100.0, 12.0),
        ] {
            assert_eq!(below_baseline(size), below, "{size}");
        }
    }

    #[test]
    fn reducing_averages_the_pixels() {
        let picture = Picture {
            width: 4,
            height: 4,
            data: (0..16).flat_map(|i| [i * 10, 100, 0, 255]).collect(),
        };
        let small = reduce(&picture, 2);
        assert_eq!((small.width, small.height), (2, 2));
        assert_eq!(small.data[..4], [25, 100, 0, 255]);
        assert_eq!(small.data[12..], [125, 100, 0, 255]);
    }

    #[test]
    fn a_picture_that_is_no_png_is_no_picture() {
        assert_eq!(decode(b"\x89PNG\r\n\x1a\n and no more", false), None);
        assert_eq!(decode(&[], false), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn apple_color_emoji_has_pictures() {
        let path = Path::new("/System/Library/Fonts/Apple Color Emoji.ttc");
        let (data, bitmaps) = ColorBitmaps::open(path, 0).unwrap();
        assert!(data.len() < 4 << 20, "{}", data.len());
        let font = skrifa::FontRef::new(&data).unwrap();
        let glyph = skrifa::MetadataProvider::charmap(&font)
            .map('\u{1f600}')
            .unwrap();
        let mut cache = PictureCache::default();
        let glyph = GlyphId(glyph.to_u32());
        let small = cache.glyph(&bitmaps, 0, glyph, 16.0).unwrap();
        assert_eq!((small.side, small.picture.width), (20.0, 20));
        let odd = cache.glyph(&bitmaps, 0, glyph, 36.0).unwrap();
        assert_eq!((odd.side, odd.picture.width), (36.0, 36));
        let large = cache.glyph(&bitmaps, 0, glyph, 500.0).unwrap();
        assert_eq!((large.side, large.picture.width), (500.0, 160));
        assert!(cache.glyph(&bitmaps, 0, GlyphId(60_000), 16.0).is_none());
    }
}
