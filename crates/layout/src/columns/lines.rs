//! The slicer for the lines of a block container (CSS Fragmentation 3 §3.3,
//! <https://www.w3.org/TR/css-break-3/#widows-orphans>): where the breaks between lines
//! are, and the columns of the fragments of the lines.

use crate::fragment::{BoxFragment, Fragment};

use super::EPSILON;
use super::facts::{ChildKind, float_top_margin, line_limits, strip_top};
use super::flow::{FlowInfo, LineBox};
use super::slice::{Content, Piece, Pos, Slicer, Tail};

impl Slicer<'_> {
    /// Cuts the lines of the block container `b` (§3.3 `orphans`,
    /// `widows`; the choices beyond the specification are measured in
    /// Chromium 148).
    pub(super) fn slice_lines(
        &mut self,
        b: &BoxFragment,
        flow: &FlowInfo,
        start: Pos,
        strip_y: f32,
        reserve: Tail,
    ) -> Content {
        let lines = flow.lines.as_slice();
        let runs = self.line_runs(b, flow, start, reserve);
        let mut content = Content::default();
        if let (Some(run), Some(line)) = (runs.last(), lines.last()) {
            content.end = Some((
                Pos {
                    column: run.at.column,
                    y: run.at.y + line.bottom - run.top,
                },
                line.bottom,
            ));
        }
        for run in &runs {
            self.report.columns = self.report.columns.max(run.at.column + 1);
            if let Some(last) = lines.get(run.lines.end - 1) {
                content
                    .tall
                    .push((run.at.column, run.at.y + last.bottom - run.top));
            }
            if !self.build {
                continue;
            }
            let dy = run.at.y - run.top;
            let ends = (lines.get(run.lines.start), lines.get(run.lines.end - 1));
            if let (Some(first), Some(last)) = ends {
                let entry = (run.at.column, first.baseline + dy, last.baseline + dy);
                content.baselines.push(entry);
            }
        }
        self.slice_line_children(b, lines, &runs, start, strip_y, &mut content);
        content
    }

    /// The runs of lines between the breaks.
    fn line_runs(
        &mut self,
        b: &BoxFragment,
        flow: &FlowInfo,
        start: Pos,
        reserve: Tail,
    ) -> Vec<LineRun> {
        let lines = flow.lines.as_slice();
        let (orphans, widows) = line_limits(&b.style);
        let inner_bottom = b.border_rect.height - b.border.bottom - b.padding.bottom;
        let end = lines.last().map_or(0.0, |l| l.bottom);
        let tail = reserve.below((inner_bottom - end).max(0.0));
        let mut runs: Vec<LineRun> = Vec::new();
        let mut next = 0;
        let mut at = self.skip(start, lines.first().map_or(0.0, |l| l.top - flow.shift));
        while let Some(line) = lines.get(next) {
            let top = line.top;
            let room = self.room(at);
            let left = lines.len() - next;
            let rest = lines.get(next..).unwrap_or_default();
            let fits = rest.partition_point(|l| l.bottom - top <= room + EPSILON);
            let first = runs.is_empty();
            // Lines that cannot leave each other without a violation do so
            // only for the edges below them.
            let least = if first { orphans } else { 1 };
            let next_room = self.columns.height(at.column + 1);
            let moved = lines.len().checked_sub(widows).and_then(|i| lines.get(i));
            let fits_next = moved.is_some_and(|l| end - l.top + tail.px <= next_room + EPSILON);
            let after = if left < least + widows && !tail.whole || !fits_next {
                tail.edge
            } else {
                tail.px
            };
            let whole = end - top + after;
            let mut take = fits;
            if fits == left && whole > room + EPSILON {
                // The lines fit, but not what follows them.
                self.shorten(whole - room);
                take = left.saturating_sub(widows).max(least);
                if take >= left {
                    take = left - 1;
                }
            } else if fits < left {
                if let Some(over) = rest.get(fits) {
                    self.shorten(over.bottom - top - room);
                }
                let after = left - fits;
                if after < widows {
                    let pulled = fits.saturating_sub(widows - after);
                    if first || pulled > 0 {
                        take = pulled.max(orphans).min(fits);
                    }
                }
                if first && take < orphans {
                    self.report.violated = true;
                    if let Some(needed) = rest.get(orphans.min(left) - 1) {
                        self.shorten(needed.bottom - top - room);
                    }
                }
            }
            if take == 0 {
                let taller = self.columns.height(at.column + 1) > self.columns.height(at.column);
                let stays = first && self.confined;
                let is_better = at.y > EPSILON || taller && at.column + 1 < self.columns.limit;
                if is_better && !stays {
                    at = self.next_column(at);
                    continue;
                }
                self.report.violated = true;
                self.shorten(line.bottom - top - room);
                take = 1;
            }
            // The last row of an inner container starts in the middle of the
            // lines: its columns have room for as many lines as at the start
            // and the end of a paragraph (measured in Chromium 148).
            let together = orphans.max(widows).min(left);
            if !first
                && at.column == self.columns.first.len()
                && take < together
                && let Some(needed) = rest.get(together - 1)
            {
                self.report.violated = true;
                self.shorten(needed.bottom - top - room);
            }
            runs.push(LineRun {
                lines: next..next + take,
                at,
                top,
            });
            next += take;
            at = self.next_column(at);
        }
        runs
    }

    /// Places the fragments of the lines and the floats and placeholders
    /// among them.
    fn slice_line_children(
        &mut self,
        b: &BoxFragment,
        lines: &[LineBox],
        runs: &[LineRun],
        start: Pos,
        strip_y: f32,
        content: &mut Content,
    ) {
        // The place of `y` of the strip on or after the line above it.
        let place = |slicer: &Self, y: f32, above: f32| {
            let line = lines
                .partition_point(|l| l.top <= y + EPSILON)
                .saturating_sub(1);
            let run = runs.partition_point(|r| r.lines.end <= line);
            match runs.get(run) {
                Some(run) if y + EPSILON >= run.top => Pos {
                    column: run.at.column,
                    y: run.at.y + y - run.top,
                },
                _ => slicer.float_place(start, y, above),
            }
        };
        let mut line = 0;
        for (index, fragment) in b.children.iter().enumerate() {
            while lines.get(line).is_some_and(|l| l.end <= index) {
                line += 1;
            }
            let on_line = lines.get(line).filter(|l| l.start <= index);
            if let Fragment::Box(child) = fragment
                && ChildKind::of(b, child) == ChildKind::Float
            {
                let above = float_top_margin(b, child);
                let at = place(self, strip_top(b, child) - above, above);
                self.slice_float(b, (index, child), at, strip_y, content);
                continue;
            }
            if !self.build {
                continue;
            }
            let rect = match fragment {
                Fragment::Box(child) => child.border_rect,
                Fragment::Text(text) => text.rect,
            };
            let at = match on_line {
                Some(line) => {
                    let at = place(self, line.top, 0.0);
                    Pos {
                        y: at.y + rect.y - line.top,
                        ..at
                    }
                }
                None => place(self, rect.y, 0.0),
            };
            content.pieces.push((
                index,
                Piece {
                    column: at.column,
                    y: at.y,
                    fragment: fragment.clone(),
                },
            ));
        }
    }
}

/// Lines that stay together in a column.
#[derive(Clone, Debug)]
struct LineRun {
    lines: std::ops::Range<usize>,
    at: Pos,
    /// The top of the first line in the strip.
    top: f32,
}
