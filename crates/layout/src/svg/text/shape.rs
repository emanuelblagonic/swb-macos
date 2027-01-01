//! The glyphs of a text: [`TextBlock::shape`].
//!
//! The shaper of HTML text (`inline/shaping.rs`) does the work: an item for each run
//! of characters of one element, with a break where the shaping stops. Its glyphs are
//! then divided into [`Fragment`]s, the longest pieces whose characters keep their
//! places among themselves.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use swb_style::ComputedStyle;
use swb_text::{FontContext, FontId, FontMetrics, GlyphId, OutlineSegment};
use unicode_segmentation::UnicodeSegmentation;

use super::{Span, TextBlock};
use crate::box_tree::{InlineFormattingContext, InlineItem};
use crate::fonts;
use crate::fragment::PositionedGlyph;
use crate::geom::{Point, Rect};
use crate::inline::{Glyph, Run, shape_items};
use crate::svg::path::{PathSegment, SvgPath};

/// A text after shaping.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shaped {
    /// In text order.
    pub(super) fragments: Vec<Fragment>,
    /// The order of the fragments on the line, if it is not that of the text: a
    /// right-to-left run whose characters move one by one.
    pub(super) visual: Option<Vec<u32>>,
    /// The clusters of the fragments, those of one fragment from left to right.
    pub(super) clusters: Vec<Cluster>,
    /// The metrics of the first font of each span, in user units.
    pub(super) metrics: Vec<FontMetrics>,
    /// The pixels of a CSS px where the text was shaped.
    pub(super) scale: f32,
}

/// Characters of one element that move as one.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Fragment {
    pub(super) span: u32,
    /// Its characters.
    pub(super) text: Range<usize>,
    /// The sum of the advances, in user units.
    pub(super) advance: f64,
    pub(super) clusters: Range<usize>,
    /// The glyphs by font, from the start of the fragment.
    pub(super) runs: Arc<[GlyphRun]>,
    /// The outlines of the glyphs that have some, with the origin on the baseline at
    /// the start of the fragment.
    pub(super) path: Option<Arc<SvgPath>>,
}

impl Fragment {
    /// The bounds of the outlines, in the space of the glyphs.
    pub(super) fn ink(&self) -> Option<Rect> {
        self.path.as_ref()?.fill_bounds()
    }
}

/// The characters that one glyph or a few glyphs stand for.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Cluster {
    pub(super) text: Range<usize>,
    /// Its start and its end from the start of the fragment.
    pub(super) start: f64,
    pub(super) end: f64,
    /// More than 1 for a ligature: the characters that a reader sees in it.
    pub(super) parts: u32,
    pub(super) rtl: bool,
}

/// Glyphs of one font.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::svg) struct GlyphRun {
    pub(in crate::svg) font: FontId,
    /// In user units.
    pub(in crate::svg) size: f32,
    pub(in crate::svg) glyphs: Arc<[PositionedGlyph]>,
    /// True if the glyphs are pictures, which have no outlines.
    pub(in crate::svg) pictures: bool,
}

/// The outlines of the glyphs shaped so far in one layout, by font, glyph
/// and size.
type OutlineCache = HashMap<(FontId, GlyphId, u32), Option<Arc<[OutlineSegment]>>>;

impl TextBlock {
    /// Shapes the text with `fonts` for a page with `scale` device pixels per px.
    /// `segments` is the budget of outline segments, which the glyphs use up.
    pub(in crate::svg) fn shape(
        &mut self,
        fonts: &mut FontContext,
        scale: f32,
        segments: &mut usize,
    ) {
        let (items, runs_of) = self.items();
        let context = InlineFormattingContext {
            id: 0,
            items,
            text: std::mem::take(&mut self.text),
        };
        let shaped = shape_items(fonts, &context, scale);
        self.text = context.text;
        let metrics = (self.spans.iter())
            .map(|span| first_font_metrics(fonts, &span.style))
            .collect();
        let mut out = Fragments {
            block: self,
            fonts,
            segments,
            outlines: OutlineCache::new(),
            open: None,
            shaped: Shaped {
                fragments: Vec::new(),
                visual: None,
                clusters: Vec::new(),
                metrics,
                scale,
            },
        };
        for (runs, of) in shaped.iter().zip(runs_of) {
            if let Some((span, range)) = of {
                out.item(runs, span, range);
            }
        }
        self.shaped = Some(Arc::new(out.shaped));
    }

    /// The text as the items of a line: one for each run of an element, with a line
    /// break where the shaping stops. Also the run of each item.
    #[allow(clippy::type_complexity)] // A pair of lists with the same indexes.
    fn items(&self) -> (Vec<InlineItem>, Vec<Option<(u32, Range<usize>)>>) {
        let mut items = Vec::new();
        let mut runs = Vec::new();
        let absolute = self.moves.iter().filter(|m| m.x.is_some() || m.y.is_some());
        let mut stops = (absolute.map(|m| m.at))
            .filter(|&at| is_grapheme_start(&self.text, at))
            .peekable();
        let mut path_before = None;
        for (i, &(start, index)) in self.runs.iter().enumerate() {
            let end = self.runs.get(i + 1).map_or(self.text.len(), |r| r.0);
            let Some(span) = self.span(index) else {
                continue;
            };
            let path = span.on_path.as_ref().map(Arc::as_ptr);
            // Text after a path still has the kerning with it.
            let mut stop = i > 0 && path.is_some() && path != path_before;
            path_before = path;
            let mut from = start;
            while from < end {
                while stops.next_if(|&at| at <= from).is_some_and(|at| at == from) {
                    stop = true;
                }
                let to = stops.peek().copied().filter(|&at| at < end).unwrap_or(end);
                if std::mem::take(&mut stop) {
                    items.push(InlineItem::LineBreak(None));
                    runs.push(None);
                }
                items.push(InlineItem::Text {
                    node: self.element,
                    style: Arc::clone(&span.style),
                    range: from..to,
                    source: None,
                });
                runs.push(Some((index, from..to)));
                from = to;
            }
        }
        (items, runs)
    }
}

/// The metrics of the first font of `style`, in user units.
fn first_font_metrics(fonts: &mut FontContext, style: &ComputedStyle) -> FontMetrics {
    let families = fonts::family_names(&style.font_family);
    let font = fonts.select(&fonts::query(style, &families));
    fonts.metrics(font, style.font_size)
}

/// True if a character that a reader sees starts at `at`: no combining mark, for
/// example.
fn is_grapheme_start(text: &str, at: usize) -> bool {
    // A few characters before it are enough to know.
    let before = text.get(..at).unwrap_or("").char_indices().rev().nth(15);
    let from = before.map_or(0, |(from, _)| from);
    let part = text.get(from..).unwrap_or("");
    let next = part.char_indices().map(|(i, _)| i).find(|i| from + i > at);
    let part = part.get(..next.unwrap_or(part.len())).unwrap_or("");
    part.is_ascii() || part.grapheme_indices(true).any(|(i, _)| from + i == at)
}

/// Divides shaped runs into fragments.
struct Fragments<'a> {
    block: &'a TextBlock,
    fonts: &'a mut FontContext,
    segments: &'a mut usize,
    outlines: OutlineCache,
    open: Option<Open>,
    shaped: Shaped,
}

/// A fragment that is not complete.
struct Open {
    span: u32,
    text: Range<usize>,
    advance: f64,
    first_cluster: usize,
    runs: Vec<GlyphRun>,
    glyphs: Vec<PositionedGlyph>,
    path: Vec<PathSegment>,
}

/// The glyphs of one cluster in a run.
struct ClusterGlyphs<'a> {
    text: Range<usize>,
    glyphs: &'a [Glyph],
}

impl Fragments<'_> {
    /// Adds the characters `range` of the element `span`, shaped as `runs`.
    fn item(&mut self, runs: &[Run], span: u32, range: Range<usize>) {
        let single = self.block.span(span).is_some_and(|s| self.moves_apart(s));
        // Where the first character of the item is: characters without a glyph are
        // part of a ligature that the element before has.
        let mut starts: Vec<usize> = runs
            .iter()
            .flat_map(|run| run.glyphs.iter().map(|g| g.cluster))
            .collect();
        starts.sort_unstable();
        starts.dedup();
        let first = starts.first().copied().unwrap_or(range.end);
        if range.start < first {
            self.without_glyphs(span, range.start..first);
        }
        for run in runs {
            let clusters = clusters_of(run, &starts, range.end);
            let rtl = (clusters.first().zip(clusters.last()))
                .is_some_and(|(a, b)| a.text.start > b.text.start);
            let pairs = clusters.iter().zip(clusters.iter().skip(1));
            let apart = single || pairs.clone().any(|(a, b)| self.splits(&a.text, &b.text));
            if rtl && apart {
                self.close();
                self.each_alone(run, &clusters, span);
                continue;
            }
            for cluster in &clusters {
                let before = self.open.as_ref().and_then(|_| self.shaped.clusters.last());
                let split = before.is_some_and(|b| self.splits(&b.text, &cluster.text));
                if single || split {
                    self.close();
                }
                self.cluster(run, cluster, span, rtl);
            }
        }
        self.close();
    }

    /// True if each character of an element has its own place: on a path, or where
    /// `textLength` spaces the characters.
    fn moves_apart(&self, span: &Span) -> bool {
        let spaced = |s: &Span| matches!(s.length, Some((_, false)));
        let mut around = std::iter::successors(Some(span), |s| self.block.span(s.parent?));
        span.on_path.is_some() || around.any(spaced)
    }

    /// True if a fragment ends between the clusters `a` and `b`.
    fn splits(&self, a: &Range<usize>, b: &Range<usize>) -> bool {
        let block = self.block;
        let turned = |c: &Range<usize>| block.rotation(c.start).is_some();
        // A list entry of a character inside of `a` moves what comes after it.
        let inside = a.start + 1..a.end;
        let first = b.start..b.start + 1;
        turned(a)
            || turned(b)
            || !block.moves_in(&first).is_empty()
            || !inside.is_empty() && !block.moves_in(&inside).is_empty()
    }

    /// Adds the clusters of a right-to-left run, each as a fragment.
    fn each_alone(&mut self, run: &Run, clusters: &[ClusterGlyphs<'_>], span: u32) {
        let first = self.shaped.fragments.len();
        // In text order; on the line they are the other way round.
        for cluster in clusters.iter().rev() {
            self.cluster(run, cluster, span, true);
            self.close();
        }
        let index = |i: usize| u32::try_from(i).unwrap_or(u32::MAX);
        let visual = (self.shaped.visual).get_or_insert_with(|| (0..index(first)).collect());
        let known = visual.len();
        visual.extend((known..first).map(index));
        visual.extend((first..self.shaped.fragments.len()).rev().map(index));
    }

    /// A fragment of no width for characters without a glyph of their own.
    fn without_glyphs(&mut self, span: u32, text: Range<usize>) {
        self.close();
        let first = self.shaped.clusters.len();
        self.shaped.clusters.push(Cluster {
            text: text.clone(),
            start: 0.0,
            end: 0.0,
            parts: 1,
            rtl: false,
        });
        self.shaped.fragments.push(Fragment {
            span,
            text,
            advance: 0.0,
            clusters: first..first + 1,
            runs: Arc::from([]),
            path: None,
        });
    }

    /// Adds a cluster to the open fragment, or opens one.
    fn cluster(&mut self, run: &Run, cluster: &ClusterGlyphs<'_>, span: u32, rtl: bool) {
        let scale = f64::from(run.scale);
        let advance: f64 = cluster.glyphs.iter().map(|g| f64::from(g.advance)).sum();
        let advance = advance / scale;
        let advance = if advance.is_finite() { advance } else { 0.0 };
        let first_cluster = self.shaped.clusters.len();
        let open = self.open.get_or_insert_with(|| Open {
            span,
            text: cluster.text.clone(),
            advance: 0.0,
            first_cluster,
            runs: Vec::new(),
            glyphs: Vec::new(),
            path: Vec::new(),
        });
        open.text.start = open.text.start.min(cluster.text.start);
        open.text.end = open.text.end.max(cluster.text.end);
        let same =
            (open.runs.last()).is_some_and(|r| r.font == run.font && r.size == run.font_size);
        if !same {
            open.end_run();
            open.runs.push(GlyphRun {
                font: run.font,
                size: run.font_size,
                glyphs: Arc::from([]),
                pictures: self.fonts.has_pictures(run.font),
            });
        }
        let start = open.advance;
        let mut pen = start;
        for g in cluster.glyphs {
            let at = PositionedGlyph {
                id: g.id,
                x: (pen + f64::from(g.x_offset) / scale) as f32,
                y: (f64::from(-g.y_offset) / scale) as f32,
            };
            open.glyphs.push(at);
            pen += f64::from(g.advance) / scale;
            let key = (run.font, g.id, run.font_size.to_bits());
            let fonts = &*self.fonts;
            let outline = self.outlines.entry(key).or_insert_with(|| {
                (fonts.glyph_outline(run.font, g.id, run.font_size)).map(Arc::from)
            });
            if let Some(outline) = outline {
                add_outline(
                    &mut open.path,
                    outline,
                    Point::new(at.x, at.y),
                    self.segments,
                );
            }
        }
        open.advance += advance;
        let text = (self.block.text.get(cluster.text.clone())).unwrap_or("");
        let parts = if text.len() <= 1 {
            1
        } else {
            u32::try_from(text.graphemes(true).count().max(1)).unwrap_or(1)
        };
        self.shaped.clusters.push(Cluster {
            text: cluster.text.clone(),
            start,
            end: open.advance,
            parts,
            rtl,
        });
    }

    /// Completes the open fragment.
    fn close(&mut self) {
        let Some(mut open) = self.open.take() else {
            return;
        };
        open.end_run();
        let index = self.shaped.fragments.len();
        if let Some(visual) = &mut self.shaped.visual {
            let known = u32::try_from(visual.len()).unwrap_or(u32::MAX);
            // `each_alone` adds its own.
            if visual.len() < index {
                visual.extend(known..u32::try_from(index).unwrap_or(u32::MAX));
            }
        }
        self.shaped.fragments.push(Fragment {
            span: open.span,
            text: open.text,
            advance: open.advance,
            clusters: open.first_cluster..self.shaped.clusters.len(),
            runs: Arc::from(open.runs),
            path: SvgPath::from_segments(&open.path).map(Arc::new),
        });
    }
}

impl Open {
    /// Gives the last run its glyphs.
    fn end_run(&mut self) {
        if let Some(run) = self.runs.last_mut()
            && !self.glyphs.is_empty()
        {
            run.glyphs = Arc::from(std::mem::take(&mut self.glyphs));
        }
    }
}

/// The clusters of `run` from left to right. `starts` are the starts of the clusters
/// of its item, in text order, which ends at `end`.
fn clusters_of<'a>(run: &'a Run, starts: &[usize], end: usize) -> Vec<ClusterGlyphs<'a>> {
    run.glyphs
        .chunk_by(|a, b| a.cluster == b.cluster)
        .filter_map(|glyphs| {
            let start = glyphs.first()?.cluster;
            let next = starts.partition_point(|&s| s <= start);
            let end = starts.get(next).copied().unwrap_or(end);
            Some(ClusterGlyphs {
                text: start..end,
                glyphs,
            })
        })
        .collect()
}

/// Appends `outline` moved by `at` to `out`, if the budget allows the
/// whole glyph.
fn add_outline(
    out: &mut Vec<PathSegment>,
    outline: &[OutlineSegment],
    at: Point,
    budget: &mut usize,
) {
    if outline.len() > *budget {
        *budget = 0;
        return;
    }
    *budget -= outline.len();
    let moved = |x: f32, y: f32| Point::new(x + at.x, y + at.y);
    out.extend(outline.iter().map(|segment| match *segment {
        OutlineSegment::MoveTo(x, y) => PathSegment::MoveTo(moved(x, y)),
        OutlineSegment::LineTo(x, y) => PathSegment::LineTo(moved(x, y)),
        OutlineSegment::QuadTo(cx, cy, x, y) => PathSegment::QuadTo(moved(cx, cy), moved(x, y)),
        OutlineSegment::CubicTo(ax, ay, bx, by, x, y) => {
            PathSegment::CubicTo(moved(ax, ay), moved(bx, by), moved(x, y))
        }
        OutlineSegment::Close => PathSegment::Close,
    }));
}
