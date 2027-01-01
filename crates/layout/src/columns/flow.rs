//! What layout keeps about a box for fragmentation (ADR 0079): the data
//! that the slicer needs to cut a box of a column strip ([`FlowInfo`]), and
//! the data of the finished pieces ([`Slice`]).

use std::sync::Arc;

use crate::block::ChildrenLayout;
use crate::fragment::BoxFragment;
use crate::geom::{Edges, Point, Rect};

use super::Strip;

/// The fragmentation data of a box: `None` in
/// [`BoxFragment::fragmentation`] for a box that is not in columns.
#[derive(Clone, Debug, Default)]
pub struct Fragmentation {
    /// The part of the box that this fragment shows, if the box continues
    /// in several columns.
    pub slice: Option<Slice>,
    /// The lines between the columns of a multi-column container (CSS
    /// Multicol 1 §5), relative to its border box. Their style and color
    /// are in the style of the container.
    pub rules: Vec<Rect>,
    /// What the slicer needs. The pieces do not have it.
    pub(crate) flow: Option<FlowInfo>,
}

/// The place of a piece in its box as if its pieces were put together
/// (CSS Fragmentation 3 §5.4, `box-decoration-break: slice`). The first
/// piece has the top edge of the box, the last one the bottom edge; the
/// border and the padding of a piece are zero at a break.
#[derive(Clone, Debug, PartialEq)]
pub struct Slice {
    /// The index of this piece in `pieces`.
    pub index: usize,
    /// The pieces of the box in this row of columns.
    pub pieces: Arc<[SlicePiece]>,
    /// The places in the columns around the box; `None` if no absolutely
    /// positioned box goes there.
    pub(crate) around: Option<Arc<Around>>,
    /// The height of the box in the rows of columns before this one: a box
    /// around one with `column-span: all` is in several rows.
    pub before: f32,
    /// The height of the box in the rows after this one.
    pub after: f32,
    /// The border widths of the whole box at the top and the bottom.
    pub border: (f32, f32),
    /// The paddings of the whole box at the top and the bottom.
    pub padding: (f32, f32),
}

/// A piece of a box in several columns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlicePiece {
    /// The origin of its border box relative to that of the first piece.
    pub origin: Point,
    /// The height of the pieces before it in the row of columns.
    pub offset: f32,
    /// Its height.
    pub height: f32,
}

/// The places above and below a box in its column and in the columns before
/// and after it, from top to bottom: the absolutely positioned boxes in the
/// box go on there. The offsets are relative to the first piece of the box.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Around {
    pub(crate) above: Vec<SlicePiece>,
    pub(crate) below: Vec<SlicePiece>,
}

impl Slice {
    /// The height of the box above this piece.
    pub fn offset(&self) -> f32 {
        self.before + self.pieces.get(self.index).map_or(0.0, |p| p.offset)
    }

    /// The height of the whole box: the sum of the heights of its pieces.
    pub fn total(&self) -> f32 {
        let row = self.pieces.last().map_or(0.0, |p| p.offset + p.height);
        self.before + row + self.after
    }

    /// The border box of the whole box as if its pieces were below each
    /// other, where `piece` is the border box of this one: painting shows
    /// a part of it in each piece.
    pub fn whole(&self, piece: Rect) -> Rect {
        Rect::new(piece.x, piece.y - self.offset(), piece.width, self.total())
    }

    /// The border widths and paddings of the whole box, from those of this
    /// piece.
    pub fn whole_edges(&self, border: &Edges, padding: &Edges) -> (Edges, Edges) {
        let with = |edges: &Edges, (top, bottom): (f32, f32)| Edges {
            top,
            bottom,
            ..*edges
        };
        (with(border, self.border), with(padding, self.padding))
    }

    /// The whole box around the piece `b`, without its content: what
    /// painting draws and cuts at the edges of the piece.
    pub fn whole_box(&self, b: &BoxFragment) -> BoxFragment {
        let (border, padding) = self.whole_edges(&b.border, &b.padding);
        BoxFragment {
            border_rect: self.whole(b.border_rect),
            border,
            padding,
            children: Arc::default(),
            hidden: None,
            fragmentation: None,
            placeholders: false,
            ..b.clone()
        }
    }
}

/// A line box of a block container: a part that a column break does not
/// cut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LineBox {
    /// The index of its first fragment among the children of its
    /// container.
    pub(crate) start: usize,
    /// The index after its last fragment. The floats among them are not
    /// part of the line.
    pub(crate) end: usize,
    /// The top of the line box, relative to the border box of the container
    /// (while its lines are laid out, to the content box).
    pub(crate) top: f32,
    /// The bottom of the line box.
    pub(crate) bottom: f32,
    /// The baseline.
    pub(crate) baseline: f32,
}

/// How the height of a box follows from its content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum HeightRule {
    /// The height of the content.
    #[default]
    Content,
    /// At least the height that layout gave it (`min-height`).
    AtLeast,
    /// The height that layout gave it (`height`, `max-height`).
    Exact,
}

/// What the slicer needs to cut a box.
#[derive(Clone, Debug, Default)]
pub(crate) struct FlowInfo {
    /// The line boxes, if the box holds inline content.
    pub(crate) lines: Vec<LineBox>,
    /// How the box ends.
    pub(crate) height: HeightRule,
    /// How far `vertical-align` moved the content of a table cell. A cell
    /// in several columns has its content at the top (measured in Chromium
    /// 148).
    pub(crate) shift: f32,
    /// For a box with `column-span: all` that spans its container: its left
    /// edge in the content box of the container.
    pub(crate) spanner: Option<f32>,
    /// The content of a multi-column container before it was cut, for the
    /// container around it.
    pub(crate) strip: Option<Arc<Strip>>,
}

impl BoxFragment {
    /// The part of its box that the fragment shows, if the box continues
    /// in several columns.
    pub fn slice(&self) -> Option<&Slice> {
        self.fragmentation.as_ref()?.slice.as_ref()
    }

    /// The borders and paddings of the whole box: its own, or for a piece of a box in
    /// several columns those of all pieces together.
    pub fn whole_edges(&self) -> (Edges, Edges) {
        match self.slice() {
            Some(slice) => slice.whole_edges(&self.border, &self.padding),
            None => (self.border, self.padding),
        }
    }

    /// The column rules of a multi-column container.
    pub fn column_rules(&self) -> &[Rect] {
        self.fragmentation.as_ref().map_or(&[], |f| &f.rules)
    }

    /// The data for the slicer.
    pub(crate) fn flow(&self) -> Option<&FlowInfo> {
        self.fragmentation.as_ref()?.flow.as_ref()
    }

    /// The column strip of a multi-column container in the columns of another one.
    pub(crate) fn strip(&self) -> Option<&Strip> {
        self.flow()?.strip.as_deref()
    }

    /// The width of the border and padding above the content.
    pub(crate) fn top_edge(&self) -> f32 {
        self.border.top + self.padding.top
    }

    /// The width of the border and padding below the content.
    pub(crate) fn bottom_edge(&self) -> f32 {
        self.border.bottom + self.padding.bottom
    }

    /// Sets the data for the slicer from the layout of the children of the
    /// box: `natural` is the height of the content, `fixed` is true for a
    /// `height` that is not `auto`. Without contents the box is not in
    /// columns.
    pub(crate) fn record_flow(&mut self, contents: Option<FlowContents>, fixed: bool) {
        let Some(contents) = contents else { return };
        let edges = self.border.vertical() + self.padding.vertical();
        let slack = self.border_rect.height - edges - contents.natural;
        // A stretched item grows with its content.
        let fixed = fixed && !self.style.height.is_auto();
        let height = if fixed || slack < -super::EPSILON {
            HeightRule::Exact
        } else if slack > super::EPSILON || super::items::has_blank_end(self) {
            HeightRule::AtLeast
        } else {
            HeightRule::Content
        };
        let top = self.top_edge();
        let mut lines = contents.lines;
        shift_lines(&mut lines, top);
        self.fragmentation = Some(Arc::new(Fragmentation {
            slice: None,
            rules: contents
                .rules
                .into_iter()
                .map(|r| r.translate(Point::new(self.border.left + self.padding.left, top)))
                .collect(),
            flow: Some(FlowInfo {
                lines,
                height,
                shift: 0.0,
                spanner: None,
                strip: contents.strip,
            }),
        }));
    }

    /// Notes that the box spans the columns of the container around it.
    pub(crate) fn mark_spanner(&mut self) {
        let mut data = self.fragmentation.take().map(Arc::unwrap_or_clone);
        let flow = data.get_or_insert_default().flow.get_or_insert_default();
        flow.spanner = Some(self.border_rect.x);
        self.fragmentation = data.map(Arc::new);
    }

    /// Moves the recorded content of a table cell by `offset`; `grew` is
    /// true if the cell became higher than its content.
    pub(crate) fn move_flow(&mut self, offset: f32, grew: bool) {
        let Some(data) = self
            .fragmentation
            .as_mut()
            .filter(|_| offset != 0.0 || grew)
        else {
            return;
        };
        let data = Arc::make_mut(data);
        for rule in &mut data.rules {
            rule.y += offset;
        }
        if let Some(flow) = &mut data.flow {
            shift_lines(&mut flow.lines, offset);
            flow.shift += offset;
            if grew && flow.height == HeightRule::Content {
                flow.height = HeightRule::AtLeast;
            }
        }
    }
}

/// Moves lines by `dy`.
pub(crate) fn shift_lines(lines: &mut [LineBox], dy: f32) {
    for line in lines {
        line.top += dy;
        line.bottom += dy;
        line.baseline += dy;
    }
}

/// The parts of [`ChildrenLayout`] that [`BoxFragment::record_flow`] reads.
#[derive(Default)]
pub(crate) struct FlowContents {
    pub(crate) natural: f32,
    pub(crate) lines: Vec<LineBox>,
    pub(crate) rules: Vec<Rect>,
    pub(crate) strip: Option<Arc<Strip>>,
}

impl ChildrenLayout {
    /// Takes the data for [`BoxFragment::record_flow`]; `None` for a box
    /// that needs none (it is not in columns and has none).
    pub(crate) fn take_flow(&mut self, fragmenting: bool) -> Option<FlowContents> {
        let columns = self.columns.take();
        if !fragmenting && columns.is_none() {
            return None;
        }
        let (rules, strip) = columns.map_or((Vec::new(), None), |c| (c.rules, c.strip));
        Some(FlowContents {
            natural: self.content_height,
            lines: std::mem::take(&mut self.lines),
            rules,
            strip,
        })
    }
}

/// What the layout of a multi-column container gives besides its
/// fragments.
#[derive(Debug)]
pub(crate) struct ColumnsResult {
    pub(crate) rules: Vec<Rect>,
    /// The strip, if the container is itself in columns.
    pub(crate) strip: Option<Arc<Strip>>,
}
