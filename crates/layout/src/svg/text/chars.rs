//! The places of the characters of a text for scripts (`SVGTextContentElement`, SVG
//! 2 §11.11, <https://svgwg.org/svg2-draft/text.html#InterfaceSVGTextContentElement>).
//!
//! Measured in Chrome 159: a character is a UTF-16 unit; the characters that a
//! reader sees as one share its place, and a ligature is divided evenly; the places
//! are multiples of 1/64 px of the screen from the start of the fragment.

use std::ops::Range;
use std::sync::Arc;

use swb_dom::NodeId;

use super::place::{Spot, pixels_per_unit, round_down, round_up, spots};
use super::shape::Cluster;
use super::{TextBlock, shape::Shaped};
use crate::geom::{Point, Rect};
use crate::svg::draw::Viewport;

/// The characters of an element in a `<text>`.
#[derive(Clone, Debug)]
pub struct TextChars {
    all: Arc<AllChars>,
    /// Its characters, as indexes of `all.units`.
    range: Range<usize>,
}

/// The characters of a whole `<text>`.
#[derive(Debug)]
struct AllChars {
    units: Vec<Unit>,
    fragments: Vec<Spot>,
    /// The bounding boxes of the fragments.
    bounds: Vec<Rect>,
}

/// A UTF-16 unit of the text.
#[derive(Clone, Copy, Debug)]
struct Unit {
    fragment: u32,
    /// Where the character starts and ends in the space of the glyphs: the end is
    /// before the start in right-to-left text.
    start: f64,
    end: f64,
}

impl TextBlock {
    /// The characters of each element of the text that the document has.
    pub(in crate::svg) fn chars(&self, viewport: Viewport, scale: f32) -> Vec<(NodeId, TextChars)> {
        let Some(shaped) = &self.shaped else {
            return Vec::new();
        };
        let (units, starts) = self.units(shaped, pixels_per_unit(shaped, scale));
        let fragments = spots(self, viewport, scale);
        let bounds = (fragments.iter().zip(&shaped.fragments))
            .map(|(spot, fragment)| spot.bounds(fragment.ink()))
            .collect();
        let all = Arc::new(AllChars {
            units,
            fragments,
            bounds,
        });
        let index = |at: usize| starts.partition_point(|&start| start < at);
        let spans = self.spans.iter().skip(self.root as usize);
        spans
            .filter_map(|span| {
                let chars = TextChars {
                    all: Arc::clone(&all),
                    range: index(span.range.start)..index(span.range.end),
                };
                Some((span.node?, chars))
            })
            .collect()
    }

    /// The UTF-16 units of the text, and the byte where the character of each starts.
    fn units(&self, shaped: &Shaped, pixels: f64) -> (Vec<Unit>, Vec<usize>) {
        let (mut units, mut starts) = (Vec::new(), Vec::new());
        for (i, fragment) in shaped.fragments.iter().enumerate() {
            let clusters = shaped.clusters.get(fragment.clusters.clone());
            let mut clusters: Vec<&Cluster> = clusters.unwrap_or_default().iter().collect();
            clusters.sort_by_key(|c| c.text.start);
            for cluster in clusters {
                let text = self.text.get(cluster.text.clone()).unwrap_or("");
                let chars = text.chars().count().max(1);
                let parts = f64::from(cluster.parts);
                for (k, (at, c)) in text.char_indices().enumerate() {
                    // Of a ligature, the characters have a part each.
                    let part = if cluster.parts as usize == chars {
                        k as f64
                    } else {
                        0.0
                    };
                    let width = (cluster.end - cluster.start) / parts;
                    let part = if cluster.rtl {
                        parts - 1.0 - part
                    } else {
                        part
                    };
                    let left = round_down(cluster.start + width * part, pixels);
                    let right = round_up(cluster.start + width * (part + 1.0), pixels);
                    let (start, end) = if cluster.rtl {
                        (right, left)
                    } else {
                        (left, right)
                    };
                    let unit = Unit {
                        fragment: u32::try_from(i).unwrap_or(u32::MAX),
                        start,
                        end,
                    };
                    for _ in 0..c.len_utf16() {
                        units.push(unit);
                        starts.push(cluster.text.start + at);
                    }
                }
            }
        }
        (units, starts)
    }
}

impl TextChars {
    /// The number of UTF-16 units.
    pub fn len(&self) -> usize {
        self.range.len()
    }

    /// True if the element has no characters.
    pub fn is_empty(&self) -> bool {
        self.range.is_empty()
    }

    fn units(&self) -> &[Unit] {
        self.all.units.get(self.range.clone()).unwrap_or_default()
    }

    /// The character `index` and its fragment.
    fn unit(&self, index: usize) -> Option<(&Unit, &Spot)> {
        let unit = self.units().get(index)?;
        Some((unit, self.all.fragments.get(unit.fragment as usize)?))
    }

    /// The length of the text with the rules of `getComputedTextLength()`: the
    /// widths of the pieces, without the space between them.
    pub fn length(&self) -> f32 {
        let pieces = self.units().chunk_by(|a, b| a.fragment == b.fragment);
        let spots = pieces.filter_map(|p| self.all.fragments.get(p.first()?.fragment as usize));
        spots.map(|spot| spot.width * spot.stretch).sum::<f64>() as f32
    }

    /// The length of the `count` characters from `index` on.
    pub fn part_length(&self, index: usize, count: usize) -> f32 {
        let end = index.saturating_add(count).min(self.len());
        let units = self.units().get(index..end).unwrap_or_default();
        let pieces = units.chunk_by(|a, b| a.fragment == b.fragment);
        let length = |piece: &[Unit]| {
            let (first, last) = (piece.first()?, piece.last()?);
            let spot = self.all.fragments.get(first.fragment as usize)?;
            Some((last.end - first.start).abs() * spot.stretch)
        };
        pieces.filter_map(length).sum::<f64>() as f32
    }

    /// Where the character `index` starts.
    pub fn start(&self, index: usize) -> Option<Point> {
        let (unit, spot) = self.unit(index)?;
        Some(spot.on_line(unit.start))
    }

    /// Where the character `index` ends.
    pub fn end(&self, index: usize) -> Option<Point> {
        let (unit, spot) = self.unit(index)?;
        Some(spot.on_line(unit.end))
    }

    /// The bounding box of the character `index`.
    pub fn extent(&self, index: usize) -> Option<Rect> {
        let (unit, spot) = self.unit(index)?;
        let x = unit.start.min(unit.end)..unit.start.max(unit.end);
        Some(spot.matrix().map_rect(&spot.area(x)))
    }

    /// The angle of the character `index` in degrees.
    pub fn angle(&self, index: usize) -> Option<f32> {
        self.unit(index).map(|(_, spot)| spot.angle as f32)
    }

    /// The character at the point `p` of the user space of the text.
    pub fn at(&self, p: Point) -> Option<usize> {
        let mut inverse = None;
        self.units().iter().position(|unit| {
            let Some(spot) = self.all.fragments.get(unit.fragment as usize) else {
                return false;
            };
            // The characters of a fragment follow each other.
            let p = match inverse {
                Some((fragment, p)) if fragment == unit.fragment => p,
                _ => {
                    let p = spot.matrix().invert().map(|m| m.apply(p));
                    inverse = Some((unit.fragment, p));
                    p
                }
            };
            let x = unit.start.min(unit.end)..unit.start.max(unit.end);
            let area = spot.area(x);
            p.is_some_and(|p| {
                // Also the edges: measured in Chrome 159.
                (area.x..=area.right()).contains(&p.x) && (area.y..=area.bottom()).contains(&p.y)
            })
        })
    }

    /// The bounding box of the characters, if there are any.
    pub fn bounds(&self) -> Option<Rect> {
        let pieces = self.units().chunk_by(|a, b| a.fragment == b.fragment);
        let boxes = pieces.filter_map(|p| self.all.bounds.get(p.first()?.fragment as usize));
        boxes.copied().reduce(|a, b| a.union(&b))
    }
}

impl Spot {
    /// The point of the line that is `x` from the start of the glyphs.
    fn on_line(&self, x: f64) -> Point {
        if self.hidden {
            return Point::default();
        }
        let (sin, cos) = self.angle.to_radians().sin_cos();
        let along = x * self.stretch;
        Point::new(
            (self.at.0 + cos * along) as f32,
            (self.at.1 + sin * along) as f32,
        )
    }
}
